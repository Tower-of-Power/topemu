// SPDX-License-Identifier: MPL-2.0
//! Single-instruction vectors captured from an NEC V20, on the instructions
//! the V30MZ shares with it.
//!
//! The vectors stay outside the repository, under
//! `$TOP_CORPUS_DIR/singlestep/v20/v1_native_binary` (see
//! `corpus/README.md`). A missing set is skipped with a message. The first
//! thousand cases of each file run; `TOP_V20_CASES` sets another number.
//!
//! The V20 is an earlier design, so this checks results, defined flags,
//! memory and `IP`, not clocks or bus cycles. What differs by design is
//! masked or left out, and listed in [`SKIPPED`], [`undefined_flags`] and
//! [`Case::applies`]. What the V30MZ itself does there is the business of
//! `WSCpuTest`, which the `cpu_programs` test of `top-machine-wswan` runs.

use std::{fs::File, io::Read, path::PathBuf};

use flate2::read::GzDecoder;
use top_v30mz::{Bus, Chip, Cpu, Fetched, Registers, Seg};

/// Files that do not apply, with the reason.
const SKIPPED: &[(&str, &str)] = &[
    ("0F", "V20 extensions, absent on the V30MZ"),
    ("63", "undefined, with a ModRM byte on the V20"),
    ("66", "V20 coprocessor escape, one byte long on the V30MZ"),
    ("67", "V20 coprocessor escape, one byte long on the V30MZ"),
    ("D6", "another XLAT on the V20, SALC on the V30MZ"),
    ("D8", "coprocessor escape: the V20 reads a memory operand"),
    ("D9", "coprocessor escape: the V20 reads a memory operand"),
    ("DA", "coprocessor escape: the V20 reads a memory operand"),
    ("DB", "coprocessor escape: the V20 reads a memory operand"),
    ("DC", "coprocessor escape: the V20 reads a memory operand"),
    ("DD", "coprocessor escape: the V20 reads a memory operand"),
    ("DE", "coprocessor escape: the V20 reads a memory operand"),
    ("DF", "coprocessor escape: the V20 reads a memory operand"),
    ("C0.6", "undefined shift, writes zero on the V30MZ"),
    ("C1.6", "undefined shift, writes zero on the V30MZ"),
    ("D0.6", "undefined shift, writes zero on the V30MZ"),
    ("D1.6", "undefined shift, writes zero on the V30MZ"),
    ("D2.6", "undefined shift, writes zero on the V30MZ"),
    ("D3.6", "undefined shift, writes zero on the V30MZ"),
    ("F6.1", "another TEST on the V20, nothing on the V30MZ"),
    ("F7.1", "another TEST on the V20, nothing on the V30MZ"),
    ("FF.7", "another PUSH on the V20, nothing on the V30MZ"),
];

const CF: u16 = 0x0001;
const PF: u16 = 0x0004;
const AF: u16 = 0x0010;
const ZF: u16 = 0x0040;
const SF: u16 = 0x0080;
const OF: u16 = 0x0800;
/// The flags both processors have; the rest of the word is fixed bits and
/// the mode flag of the V20.
const FLAGS: u16 = 0x0fd5;

/// Flags the manuals leave undefined, from the metadata of the vector set.
fn undefined_flags(file: &str) -> u16 {
    let (opcode, field) = file.split_once('.').unwrap_or((file, ""));
    match (opcode, field) {
        (
            "08" | "09" | "0A" | "0B" | "0C" | "0D" | "20" | "21" | "22" | "23" | "24" | "25"
            | "30" | "31" | "32" | "33" | "34" | "35" | "84" | "85" | "A8" | "A9",
            _,
        )
        | ("80" | "81" | "82" | "83", "1" | "4" | "6")
        | ("D0" | "D1", "4" | "5" | "7")
        | ("F6" | "F7", "0") => AF,
        ("27" | "2F", _) | ("C0" | "C1" | "D2" | "D3", "0" | "1" | "2" | "3") => OF,
        ("37" | "3F", _) => OF | SF | ZF | PF,
        ("69" | "6B", _) | ("F6" | "F7", "4" | "5") => SF | ZF | AF | PF,
        ("C0" | "C1", _) => OF | AF,
        ("D2" | "D3" | "D4" | "D5", _) => OF | AF | CF,
        ("F6" | "F7", "6" | "7") => OF | SF | ZF | AF | PF | CF,
        _ => 0,
    }
}

struct Memory {
    bytes: Vec<u8>,
    written: Vec<u32>,
}

impl Bus for Memory {
    fn fetch(&mut self, address: u32) -> Fetched {
        Fetched {
            low: self.bytes[address as usize],
            high: None,
            wait: 0,
        }
    }

    fn read(&mut self, address: u32, _: u32) -> u8 {
        self.bytes[address as usize]
    }

    fn write(&mut self, address: u32, value: u8, _: u32) {
        self.bytes[address as usize] = value;
        self.written.push(address);
    }

    fn port_in(&mut self, _: u16, _: u32) -> u8 {
        0xff
    }

    fn port_out(&mut self, _: u16, _: u8, _: u32) {}

    fn interrupt_acknowledge(&mut self) -> u8 {
        unreachable!("no interrupt is requested")
    }
}

/// Registers in the order of the file: `AX BX CX DX CS SS DS ES SP BP SI DI
/// IP FLAGS`.
type Snapshot = [u16; 14];
const AX: usize = 0;
const CX: usize = 2;
const SS: usize = 5;
const SP: usize = 8;
const IP: usize = 12;
const FL: usize = 13;
/// Index in the register file of the core for the eight general registers of
/// a [`Snapshot`], by position.
const GENERAL: [(usize, usize); 8] = [
    (0, 0),
    (1, 3),
    (2, 1),
    (3, 2),
    (8, 4),
    (9, 5),
    (10, 6),
    (11, 7),
];
const SEGMENTS: [(usize, Seg); 4] = [(4, Seg::Cs), (5, Seg::Ss), (6, Seg::Ds), (7, Seg::Es)];

fn load(cpu: &mut Cpu, from: &Snapshot) {
    for (at, index) in GENERAL {
        cpu.regs.gpr[index] = from[at];
    }
    for (at, seg) in SEGMENTS {
        cpu.regs.set_seg(seg, from[at]);
    }
    cpu.regs.ip = from[IP];
    cpu.regs.set_flags(from[FL]);
}

fn snapshot(cpu: &Cpu) -> Snapshot {
    let mut to = [0; 14];
    for (at, index) in GENERAL {
        to[at] = cpu.regs.gpr[index];
    }
    for (at, seg) in SEGMENTS {
        to[at] = cpu.regs.seg(seg);
    }
    to[IP] = cpu.regs.ip;
    to[FL] = cpu.regs.flags;
    to
}

// --- The file format: nested chunks of a four-letter name, a length and data

fn word(data: &[u8]) -> u32 {
    u32::from_le_bytes(data[..4].try_into().unwrap())
}

fn chunks(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let (head, rest) = data.split_at_checked(8)?;
        let (body, rest) = rest.split_at(word(&head[4..]) as usize);
        data = rest;
        Some((&head[..4], body))
    })
}

#[derive(Default)]
struct State {
    regs: Snapshot,
    ram: Vec<(u32, u8)>,
}

/// A state chunk. Registers it leaves out keep the value of `before`.
fn state(data: &[u8], before: Snapshot) -> State {
    let mut state = State {
        regs: before,
        ram: Vec::new(),
    };
    for (name, body) in chunks(data) {
        match name {
            b"REGS" => {
                let present = u16::from_le_bytes([body[0], body[1]]);
                let mut values = body[2..].chunks_exact(2);
                for (at, reg) in state.regs.iter_mut().enumerate() {
                    if present >> at & 1 != 0 {
                        let value = values.next().unwrap();
                        *reg = u16::from_le_bytes([value[0], value[1]]);
                    }
                }
            }
            b"RAM " => {
                state.ram = body[4..]
                    .chunks_exact(5)
                    .map(|entry| (word(entry) & 0xf_ffff, entry[4]))
                    .collect();
            }
            _ => {}
        }
    }
    state
}

#[derive(Default)]
struct Case {
    name: String,
    /// Instruction bytes, prefixes first.
    bytes: Vec<u8>,
    before: State,
    after: State,
}

impl Case {
    fn new(data: &[u8]) -> Self {
        let mut case = Self::default();
        for (name, body) in chunks(&data[4..]) {
            match name {
                b"NAME" => case.name = String::from_utf8_lossy(&body[4..]).into(),
                b"BYTS" => case.bytes = body[4..].to_vec(),
                b"INIT" => case.before = state(body, [0; 14]),
                b"FINA" => case.after = state(body, case.before.regs),
                _ => {}
            }
        }
        case
    }

    fn prefixes(&self) -> &[u8] {
        let is_prefix =
            |byte: &u8| matches!(byte, 0x26 | 0x2e | 0x36 | 0x3e | 0x64 | 0x65 | 0xf0..=0xf3);
        let end = self.bytes.iter().position(|byte| !is_prefix(byte));
        &self.bytes[..end.unwrap_or(0)]
    }

    /// Cases of a shared instruction that still differ by design.
    fn applies(&self, file: &str) -> bool {
        // The repeat-while-carry prefixes of the V20 do nothing here.
        if self
            .prefixes()
            .iter()
            .any(|byte| matches!(byte, 0x64 | 0x65))
        {
            return false;
        }
        let [al, _] = self.before.regs[AX].to_le_bytes();
        let [cl, _] = self.before.regs[CX].to_le_bytes();
        let last = *self.bytes.last().unwrap();
        let (opcode, field) = file.split_once('.').unwrap_or((file, ""));
        match opcode {
            // The V20 does not reduce shift counts modulo 32, and a count of
            // zero leaves its flags alone; the V30MZ computes them (U-4372).
            "C0" | "C1" | "D2" | "D3" => {
                let count = if opcode.starts_with('C') { last } else { cl };
                count < 32 && (count != 0 || matches!(field, "0" | "1" | "2" | "3"))
            }
            // With the auxiliary carry set the V20 moves the limit of the
            // high digit from 0x99 to 0x9F, as the 8086 does. The V30MZ does
            // not (`WSCpuTest`).
            "27" | "2F" => self.before.regs[FL] & AF == 0 || !(0x9a..=0x9f).contains(&al),
            // The V20 raises no divide error for AAM 0, and AAD multiplies by
            // ten whatever its operand says.
            "D4" => last != 0,
            "D5" => last == 10,
            // PUSH SP in its long encoding (U-4377).
            "FF" => field != "6" || last != 0xf4,
            _ => true,
        }
    }
}

/// Runs one case and describes the first difference.
fn run(file: &str, case: &Case, memory: &mut Memory) -> Result<(), String> {
    for &(address, value) in &case.before.ram {
        memory.bytes[address as usize] = value;
    }
    let mut cpu = Cpu::new(Chip::Sphinx);
    load(&mut cpu, &case.before.regs);
    let repeated = matches!(file.as_bytes()[0], b'6' | b'A')
        && case.prefixes().iter().any(|byte| byte & 0xfe == 0xf2);
    loop {
        cpu.step(memory, false);
        if !repeated || cpu.regs.ip != case.before.regs[IP] {
            break;
        }
    }

    let mask = FLAGS & !undefined_flags(file);
    let mut expected = case.after.regs;
    let mut actual = snapshot(&cpu);
    expected[FL] &= mask;
    actual[FL] &= mask;
    let mut result = Ok(());
    if actual != expected {
        result = Err(format!("registers {actual:04x?}, expected {expected:04x?}"));
    }
    // Where the flag word went: PUSHF, or an interrupt entry.
    let flags_at = match file {
        "9C" => 0,
        _ => 4,
    };
    let pushes_flags = matches!(file, "9C" | "62" | "CC" | "CD" | "CE")
        || matches!(file, "F6.6" | "F6.7" | "F7.6" | "F7.7");
    let flags_word = expected[SP].wrapping_add(flags_at);
    let flag_bytes = [flags_word, flags_word.wrapping_add(1)]
        .map(|offset| Registers::physical(expected[SS], offset));
    let expect = |address: u32| {
        let of = |ram: &[(u32, u8)]| ram.iter().rev().find(|entry| entry.0 == address).copied();
        of(&case.after.ram)
            .or_else(|| of(&case.before.ram))
            .map(|entry| entry.1)
    };
    let touched = case.after.ram.iter().map(|entry| entry.0);
    for address in touched.chain(memory.written.iter().copied()) {
        let mut bits = 0xff;
        if pushes_flags {
            if address == flag_bytes[0] {
                bits = mask.to_le_bytes()[0];
            } else if address == flag_bytes[1] {
                bits = mask.to_le_bytes()[1];
            }
        }
        let here = memory.bytes[address as usize];
        if result.is_ok() && expect(address).is_none_or(|there| (here ^ there) & bits != 0) {
            result = Err(format!(
                "memory {address:05x} is {here:02x}, expected {:02x?}",
                expect(address)
            ));
        }
    }

    // Unlisted memory reads as NOP, as after the capture.
    for (address, _) in &case.before.ram {
        memory.bytes[*address as usize] = 0x90;
    }
    for address in memory.written.drain(..) {
        memory.bytes[address as usize] = 0x90;
    }
    result
}

#[test]
fn v20_vectors() {
    let Some(corpus) = std::env::var_os("TOP_CORPUS_DIR").map(PathBuf::from) else {
        eprintln!("skipping the V20 vectors: TOP_CORPUS_DIR is unset");
        return;
    };
    let Ok(entries) = std::fs::read_dir(corpus.join("singlestep/v20/v1_native_binary")) else {
        eprintln!("skipping the V20 vectors: not in the corpus");
        return;
    };
    let limit = std::env::var("TOP_V20_CASES").map_or(1000, |cases| cases.parse().unwrap());
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    paths.sort();
    let mut memory = Memory {
        bytes: vec![0x90; 0x10_0000],
        written: Vec::new(),
    };
    let (mut files, mut total, mut failures) = (0, 0u32, Vec::new());
    for path in paths {
        let name = path.file_name().unwrap().to_str().unwrap();
        let Some(file) = name.strip_suffix(".MOO.gz") else {
            continue;
        };
        if SKIPPED.iter().any(|&(skip, _)| file == skip) || file.starts_with("0F") {
            continue;
        }
        let mut data = GzDecoder::new(File::open(&path).unwrap());
        let (mut cases, mut failed, mut first) = (0, 0, String::new());
        let mut head = [0; 8];
        while cases < limit && data.read_exact(&mut head).is_ok() {
            let mut body = vec![0; word(&head[4..]) as usize];
            data.read_exact(&mut body).unwrap();
            if &head[..4] != b"TEST" {
                continue;
            }
            let case = Case::new(&body);
            if !case.applies(file) {
                continue;
            }
            cases += 1;
            if let Err(difference) = run(file, &case, &mut memory) {
                if failed == 0 {
                    first = format!("{} {:02x?}: {difference}", case.name, case.bytes);
                }
                failed += 1;
            }
        }
        files += 1;
        total += cases;
        if failed != 0 {
            failures.push(format!("{file}: {failed} of {cases}, first {first}"));
        }
    }
    eprintln!("{total} cases of {files} files");
    assert!(files != 0, "no vector files");
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
