// SPDX-License-Identifier: MPL-2.0
//! The external single-step vectors. They come from the interpreter of one
//! emulator, so a difference is a question for the documents, not a proof.

use std::collections::{BTreeMap, BTreeSet};
use std::{env, fs, path::PathBuf, process::Command};

use top_r3000::{Bus, BusFault, Coprocessor, Cpu, Load, RESET_VECTOR, Snapshot, Width};
use top_state::{Pod, Put};

const MANIFEST: &str = include_str!("../../../corpus/singlestep/r3000.sha256");
const EXCEPTIONS: &str = include_str!("../../../corpus/singlestep/r3000.exceptions.tsv");

/// Prints the SHA-256 of every file named on the command line.
const HASH: &str = r"
import hashlib, pathlib, sys
for name in sys.argv[1:]:
    print(hashlib.sha256(pathlib.Path(name).read_bytes()).hexdigest())
";

fn data_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// Reads little-endian fields from a vector file.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, count: usize) -> &'a [u8] {
        let (head, rest) = self.0.split_at(count);
        self.0 = rest;
        head
    }

    fn word(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes(4).try_into().expect("four bytes"))
    }

    /// The low half of a 64-bit field.
    fn long(&mut self) -> u32 {
        let low = self.word();
        self.word();
        low
    }
}

/// The processor state of a vector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct State {
    gpr: [u32; 32],
    hi: u32,
    lo: u32,
    epc: u32,
    tar: u32,
    cause: u32,
    pc: u32,
    /// Target of the open jump or branch.
    target: u32,
    slot: bool,
    taken: bool,
    load: Option<Load>,
}

impl State {
    fn read(reader: &mut Reader<'_>) -> Self {
        let gpr = [(); 32].map(|()| reader.word());
        let [hi, lo, epc, tar, cause, pc] = [(); 6].map(|()| reader.word());
        let target = reader.word();
        let [slot, taken] = [(); 2].map(|()| reader.word() != 0);
        // The register is -1 when no load is open.
        let register = u8::try_from(reader.word()).ok();
        let value = reader.word();
        Self {
            gpr,
            hi,
            lo,
            epc,
            tar,
            cause,
            pc,
            target,
            slot,
            taken,
            load: register.map(|register| Load::new(register, value)),
        }
    }

    /// `base` with every field a vector gives replaced.
    fn over(&self, base: &Snapshot) -> Snapshot {
        let next = if self.slot && self.taken {
            self.target
        } else {
            self.pc.wrapping_add(4)
        };
        let mut old = Bytes::default();
        base.put(&mut old);
        let mut new = Bytes::default();
        // The order of the fields in `Snapshot`; gaps keep their old bytes.
        new.keep(&old, 2);
        self.gpr.put(&mut new);
        [self.hi, self.lo, self.pc, next].put(&mut new);
        self.slot.put(&mut new);
        (self.slot && self.taken).put(&mut new);
        self.load.put(&mut new);
        new.keep(&old, 4);
        (self.cause & !LINES).put(&mut new);
        self.epc.put(&mut new);
        new.keep(&old, 12);
        self.tar.put(&mut new);
        new.keep(&old, old.0.len() - new.0.len());
        let mut snapshot = Snapshot::RESET;
        snapshot
            .get(&mut new.0.as_slice())
            .expect("a valid snapshot");
        snapshot
    }
}

/// The external lines in `CAUSE`. The core stores none of them, and the
/// console connects only the first. The vectors hold random values there.
const LINES: u32 = 0xfc00;

/// `MTC0 r0, SR`.
const CLEAR_STATUS: u32 = 0x4080_6000;

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    /// Copies the next `count` bytes of `old`.
    fn keep(&mut self, old: &Self, count: usize) {
        let at = self.0.len();
        self.0.extend_from_slice(&old.0[at..at + count]);
    }
}

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Memory by byte. A byte the vector does not list reads zero: the lists
/// name only the bytes that `LWL` and `LWR` use, not the whole word.
#[derive(Default)]
struct Memory {
    code: (u32, u32),
    read: BTreeMap<u32, u8>,
    written: BTreeMap<u32, u8>,
}

/// The addresses and bytes of an access.
fn split(address: u32, value: u32, size: u32) -> impl Iterator<Item = (u32, u8)> {
    (0..size).map(move |at| (address.wrapping_add(at), value.to_le_bytes()[at as usize]))
}

impl Bus for Memory {
    fn fetch(&mut self, address: u32) -> Result<u32, BusFault> {
        assert_eq!(address, self.code.0, "fetch address");
        Ok(self.code.1)
    }

    fn load(&mut self, address: u32, width: Width) -> Result<u32, BusFault> {
        let size = width.mask().count_ones() / 8;
        let bytes = split(address, 0, size).map(|(at, _)| self.read.get(&at).copied().unwrap_or(0));
        Ok(bytes
            .enumerate()
            .fold(0, |value, (at, byte)| value | u32::from(byte) << (at * 8)))
    }

    fn store(&mut self, address: u32, width: Width, value: u32) -> Result<(), BusFault> {
        self.written
            .extend(split(address, value, width.mask().count_ones() / 8));
        Ok(())
    }

    fn store_partial(&mut self, address: u32, value: u32, mask: u32) -> Result<(), BusFault> {
        let selected = split(address, value, 4)
            .zip(split(address, mask, 4))
            .filter(|(_, (_, mask))| *mask != 0);
        self.written.extend(selected.map(|(byte, _)| byte));
        Ok(())
    }
}

/// The vectors use no coprocessor.
struct NoCoprocessor;

impl Coprocessor for NoCoprocessor {
    fn read_data(&mut self, _: u8) -> u32 {
        unreachable!()
    }
    fn write_data(&mut self, _: u8, _: u32) {
        unreachable!()
    }
    fn read_control(&mut self, _: u8) -> u32 {
        unreachable!()
    }
    fn write_control(&mut self, _: u8, _: u32) {
        unreachable!()
    }
    fn command(&mut self, _: u32) -> u8 {
        unreachable!()
    }
}

/// Runs the next vector of a file. Returns its name and the difference.
fn check(reader: &mut Reader<'_>) -> (String, Result<(), String>) {
    let name = reader.bytes(51);
    let name = String::from_utf8_lossy(&name[1..=usize::from(name[0])]).into_owned();
    let (word, address) = (reader.word(), reader.word());
    let initial = State::read(reader);
    let expected = State::read(reader);
    let mut memory = Memory {
        code: (address, word),
        ..Memory::default()
    };
    let mut stores = BTreeMap::new();
    for _ in 0..reader.word() {
        let (value, action, address, size) =
            (reader.long(), reader.word(), reader.long(), reader.word());
        match action {
            1 => memory.read.extend(split(address, value, size)),
            2 => stores.extend(split(address, value, size)),
            _ => {}
        }
    }

    // The vectors start with `SR` zero: exception vectors in RAM.
    let mut cpu = Cpu::new();
    let mut boot = Memory {
        code: (RESET_VECTOR, CLEAR_STATUS),
        ..Memory::default()
    };
    cpu.step(&mut boot, &mut NoCoprocessor);
    let base = *cpu.snapshot();
    cpu.restore(&initial.over(&base)).expect("a valid snapshot");
    cpu.step(&mut memory, &mut NoCoprocessor);

    let actual = *cpu.snapshot();
    let wanted = expected.over(&actual);
    let result = if actual != wanted {
        Err(format!("{word:08x}\n got {actual:x?}\nwant {wanted:x?}"))
    } else if memory.written != stores {
        Err(format!(
            "{word:08x} wrote {:x?}, not {stores:x?}",
            memory.written
        ))
    } else {
        Ok(())
    };
    (name, result)
}

#[test]
#[ignore = "requires Python 3 and the pinned TOP_CORPUS_DIR R3000 corpus"]
fn sst_r3000() {
    let root = PathBuf::from(env::var_os("TOP_CORPUS_DIR").expect("set TOP_CORPUS_DIR"))
        .join("singlestep/r3000");
    let pinned: Vec<_> = data_lines(MANIFEST)
        .map(|line| line.split_once("  ").expect("SHA-256 manifest row"))
        .collect();
    let paths: Vec<_> = pinned.iter().map(|(_, file)| root.join(file)).collect();
    let output = Command::new("python3")
        .args(["-c", HASH])
        .args(&paths)
        .output()
        .expect("launch Python 3");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let digests = String::from_utf8(output.stdout).expect("hexadecimal digests");
    assert!(digests.lines().eq(pinned.iter().map(|(digest, _)| *digest)));

    // Selectors are a manifest file or file#vector name.
    let exceptions: BTreeMap<_, _> = data_lines(EXCEPTIONS)
        .map(|line| line.split_once('\t').expect("TSV exception row"))
        .collect();
    let mut used = BTreeSet::new();
    let mut failures = Vec::new();
    let mut count = 0;
    for ((_, file), path) in pinned.iter().zip(&paths) {
        let data = fs::read(path).expect("a vector file");
        let mut reader = Reader(&data);
        let total = reader.word();
        let mut failed = 0;
        for _ in 0..total {
            let (name, result) = check(&mut reader);
            let context = format!("{file}#{name}");
            let excepted = [*file, context.as_str()]
                .into_iter()
                .find_map(|selector| exceptions.get_key_value(selector));
            if let Some((selector, _)) = excepted {
                used.insert(*selector);
            } else {
                count += 1;
                if let Err(message) = result {
                    failed += 1;
                    if failed <= 2 {
                        failures.push(format!("{context}: {message}"));
                    }
                }
            }
        }
        assert!(reader.0.is_empty(), "{file}: bytes left");
        if failed > 0 {
            failures.push(format!("{file}: {failed} of {total} differ"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(count > 0, "no vectors compared");
    assert!(exceptions.keys().all(|selector| used.contains(selector)));
    eprintln!("Compared {count} R3000 vectors");
}
