// SPDX-License-Identifier: MPL-2.0
//! One-instruction vectors recorded from a 386EX, `SingleStepTests/80386` at
//! revision `96d4dca`. They are data for a local run and never enter the
//! repository.
//!
//! To run them, unpack the `.MOO.gz` files of `v1_ex_real_mode` into a folder:
//!
//! ```text
//! I386_VECTORS=<folder> cargo test --release -p top-i386 --test vectors -- --ignored --nocapture
//! ```
//!
//! `I386_FILTER=<name>` runs only the files that start with this name. The
//! report has one line for each file, which is one opcode with its prefixes:
//! passed, failed, and missing: not implemented yet or known not to work. Only
//! the opcodes and vectors listed here may be missing. With
//! `I386_EVERY=1` it also lists every failure, not only the first.
//!
//! # What a vector compares
//!
//! Every register, the defined bits of the flags, every byte of memory that
//! the recording lists, and that no other byte changed. The recording ends
//! with a `HLT`, which the harness does not run: it counts in the expected
//! `EIP` only. The data and port cycles of the bus are compared too: their
//! order, kind, address and width, and what goes out to a port. Clocks and
//! instruction fetches are not, because the
//! 386EX is not an SX and the prefetch queue is not there yet.
//!
//! # Format
//!
//! A file is a list of chunks: a name of four characters, a little-endian
//! length, and the content. `TEST` chunks contain an index and more chunks:
//! `NAME`, `INIT` and `FINA` with `RG32` and `RAM `, `EXCP` and `HASH`.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::{env, fs, thread};

use top_i386::regs::{FLAGS_DEFINED, gpr};
use top_i386::{Bus, Cpu, Event, Port, Purpose, Reply, Seg};
use top_x86::{AF, CF, OF, PF, SF, ZF};

/// Vectors that their author has withdrawn. They count as not implemented.
const REVOKED: [&str; 1] = ["8abbbc61a5866292b0bc816660d7b334bea7962a"];

/// Repeated instructions that overwrite themselves: file and index. The
/// processor still runs the bytes that it had fetched before, which needs the
/// prefetch queue (U-4728). They count as not implemented.
const PREFETCHED: [(&str, u32); 4] = [
    ("67A5", 442),
    ("6766A5", 442),
    ("67AB", 458),
    ("6766AB", 458),
];

/// Longest repeated instruction: the recordings keep `CX` below 128.
const STEPS: usize = 200;

/// Flags that the manual leaves undefined and that follow no known rule, by
/// the opcode in the file name. `BSF` and `BSR` set all of them by rule when
/// the source is zero, so the table counts only for the other sources.
const UNDEFINED: &[(&str, u32)] = &[
    ("0FAF", MULTIPLY),
    ("0FBC", SCAN),
    ("0FBD", SCAN),
    ("69", MULTIPLY),
    ("6B", MULTIPLY),
    ("F6.4", MULTIPLY),
    ("F6.5", MULTIPLY),
    ("F6.6", DIVIDE),
    ("F6.7", DIVIDE),
    ("F7.4", MULTIPLY),
    ("F7.5", MULTIPLY),
    ("F7.6", DIVIDE),
    ("F7.7", DIVIDE),
];
const MULTIPLY: u32 = SF | ZF | AF | PF;
const SCAN: u32 = OF | SF | AF | PF | CF;
const DIVIDE: u32 = OF | SF | ZF | AF | PF | CF;

/// Opcodes that the crate does not execute yet, by file name: `CLTS`, `WAIT`.
const MISSING: [&str; 2] = ["0F06", "9B"];

const HLT: u8 = 0xf4;

/// First offset beyond a real-mode segment.
const LIMIT: u32 = 0x1_0000;

const MEMORY: usize = 1 << 24;

/// Content of the memory that a vector does not list.
const UNLISTED: u8 = 0xa5;

struct Board {
    memory: Vec<u8>,
    /// Addresses the instruction wrote.
    written: Vec<u32>,
    /// Cycles in order, without the instruction fetches.
    cycles: Vec<Cycle>,
}

/// A data cycle of the bus.
#[derive(Debug, PartialEq, Eq)]
struct Cycle {
    /// Status of the processor's pins: one of the constants below.
    status: u8,
    address: u32,
    word: bool,
    /// What goes out to a port. Memory is compared by its content instead.
    value: u16,
}

const PORT_READ: u8 = 2;
const PORT_WRITE: u8 = 3;
const READ: u8 = 6;
const WRITE: u8 = 7;

impl Board {
    fn put(&mut self, address: u32, value: u8) {
        self.memory[address as usize] = value;
        self.written.push(address);
    }

    fn log(&mut self, status: u8, address: u32, word: bool, value: u16) {
        self.cycles.push(Cycle {
            status,
            address,
            word,
            value,
        });
    }
}

impl Bus for Board {
    fn read(&mut self, address: u32, word: bool, purpose: Purpose, _: u32) -> Reply {
        if purpose != Purpose::Fetch {
            self.log(READ, address, word, 0);
        }
        let at = address as usize;
        let high = if word { self.memory[at + 1] } else { 0 };
        Reply {
            value: u16::from_le_bytes([self.memory[at], high]),
            wait: 0,
        }
    }

    fn write(&mut self, address: u32, value: u16, word: bool, _: Purpose, _: u32) -> u32 {
        self.log(WRITE, address, word, 0);
        let [low, high] = value.to_le_bytes();
        self.put(address, low);
        if word {
            self.put(address + 1, high);
        }
        0
    }

    /// Nothing answers but a register of the 386EX itself at port 22h.
    fn port_in(&mut self, port: u32, word: bool, _: u32) -> Reply {
        self.log(PORT_READ, port, word, 0);
        let value = if port == 0x22 { 0x427f } else { 0xffff };
        Reply { value, wait: 0 }
    }

    fn port_out(&mut self, port: u32, value: u16, word: bool, _: u32) -> u32 {
        self.log(PORT_WRITE, port, word, value);
        0
    }

    fn hold_allowed(&mut self, _: bool, _: u32) {}

    fn interrupt_acknowledge(&mut self, _: bool, _: u32) -> Reply {
        unreachable!("no vector has an external interrupt")
    }
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

/// The chunks of a content, in order.
fn chunks(mut rest: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let (head, tail) = rest.split_at(8);
        let (content, next) = tail.split_at(word(&head[4..]) as usize);
        rest = next;
        Some((&head[..4], content))
    })
}

/// Registers in the order of the format.
const REGISTERS: [&str; 20] = [
    "cr0", "cr3", "eax", "ebx", "ecx", "edx", "esi", "edi", "ebp", "esp", "cs", "ds", "es", "fs",
    "gs", "ss", "eip", "eflags", "dr6", "dr7",
];
const CS: usize = 10;
const SS: usize = 15;
const EIP: usize = 16;
const EFLAGS: usize = 17;
const GENERAL: [usize; 8] = [
    gpr::EAX,
    gpr::EBX,
    gpr::ECX,
    gpr::EDX,
    gpr::ESI,
    gpr::EDI,
    gpr::EBP,
    gpr::ESP,
];
const SEGMENTS: [Seg; 6] = [Seg::Cs, Seg::Ds, Seg::Es, Seg::Fs, Seg::Gs, Seg::Ss];

type State = [u32; REGISTERS.len()];

#[derive(Default)]
struct Snapshot<'a> {
    registers: State,
    /// Address and value.
    memory: &'a [u8],
}

impl<'a> Snapshot<'a> {
    /// `registers` are the values of those that the snapshot leaves out.
    fn new(content: &'a [u8], registers: State) -> Self {
        let mut snapshot = Self {
            registers,
            memory: &[],
        };
        for (name, content) in chunks(content) {
            match name {
                b"RG32" => {
                    let mask = word(content);
                    let mut values = content[4..].chunks_exact(4).map(word);
                    for (index, register) in snapshot.registers.iter_mut().enumerate() {
                        if mask >> index & 1 != 0 {
                            *register = values.next().unwrap();
                        }
                    }
                }
                b"RAM " => snapshot.memory = &content[4..],
                _ => {}
            }
        }
        snapshot
    }

    fn bytes(&self) -> impl Iterator<Item = (u32, u8)> + use<'a> {
        self.memory
            .chunks_exact(5)
            .map(|entry| (word(entry), entry[4]))
    }
}

fn load(state: &State) -> Cpu {
    let mut cpu = Cpu::reset();
    let r = &mut cpu.registers;
    r.cr0 = state[0];
    r.cr3 = state[1];
    for (index, value) in GENERAL.into_iter().zip(&state[2..]) {
        r.gpr[index] = *value;
    }
    for (seg, value) in SEGMENTS.into_iter().zip(&state[CS..]) {
        r.load_real(seg, u16::try_from(*value).unwrap());
    }
    r.eip = state[EIP];
    r.eflags = state[EFLAGS] & FLAGS_DEFINED | 2;
    r.dr6 = state[18];
    r.dr7 = state[19];
    cpu
}

fn store(cpu: &Cpu) -> State {
    let r = &cpu.registers;
    let mut state = [0; REGISTERS.len()];
    state[0] = r.cr0;
    state[1] = r.cr3;
    for (index, value) in GENERAL.into_iter().zip(&mut state[2..]) {
        *value = r.gpr[index];
    }
    for (seg, value) in SEGMENTS.into_iter().zip(&mut state[CS..]) {
        *value = r.seg[seg as usize].selector.into();
    }
    state[EIP] = r.eip;
    state[EFLAGS] = r.eflags;
    state[18] = r.dr6;
    state[19] = r.dr7;
    state
}

/// Cycles of a `CYCL` record that are not instruction fetches. A cycle starts
/// at the clock with a valid address; its data is on the bus one clock later,
/// the byte of an odd address in the high half.
fn data_cycles(clocks: &[u8]) -> Vec<Cycle> {
    const ADDRESS_VALID: u8 = 1;
    const HIGH_BYTE_OFF: u8 = 1;
    let clocks: Vec<_> = clocks.chunks_exact(15).collect();
    let mut cycles = Vec::new();
    for (index, clock) in clocks.iter().enumerate() {
        let status = clock[11];
        if clock[0] & ADDRESS_VALID == 0 || !matches!(status, PORT_READ | PORT_WRITE | READ | WRITE)
        {
            continue;
        }
        let address = word(&clock[1..]);
        let word = address & 1 == 0 && clock[8] & HIGH_BYTE_OFF == 0;
        let data = clocks[index + 1];
        let value = match (status, address & 1) {
            (PORT_WRITE, 0) if word => u16::from_le_bytes([data[9], data[10]]),
            (PORT_WRITE, 0) => data[9].into(),
            (PORT_WRITE, _) => data[10].into(),
            _ => 0,
        };
        cycles.push(Cycle {
            status,
            address,
            word,
            value,
        });
    }
    cycles
}

enum Verdict {
    Passed,
    /// Known not to work: [`REVOKED`] and [`PREFETCHED`].
    Skipped,
    /// The crate reports that it does not execute the instruction.
    Missing,
    Failed(String),
}

fn check(board: &mut Board, test: &[u8], undefined: u32) -> Verdict {
    let (mut first, mut last) = (&[][..], &[][..]);
    let (mut exception, mut title) = (None, "");
    let mut recorded = Vec::new();
    let mut length = 0;
    for (name, content) in chunks(&test[4..]) {
        match name {
            b"NAME" => title = std::str::from_utf8(&content[4..]).unwrap(),
            b"BYTS" => length = word(content),
            b"INIT" => first = content,
            b"FINA" => last = content,
            b"EXCP" => exception = Some((content[0], word(&content[1..]))),
            b"CYCL" => recorded = data_cycles(&content[4..]),
            b"HASH" => {
                let hash = content.iter().fold(String::new(), |mut text, byte| {
                    write!(text, "{byte:02x}").unwrap();
                    text
                });
                if REVOKED.contains(&hash.as_str()) {
                    return Verdict::Skipped;
                }
            }
            _ => {}
        }
    }
    let first = Snapshot::new(first, State::default());
    let last = Snapshot::new(last, first.registers);
    for (address, value) in first.bytes() {
        board.memory[address as usize] = value;
    }
    board.written.clear();
    board.cycles.clear();
    let mut cpu = load(&first.registers);
    let start = cpu.registers.eip;
    let mut raised = None;
    let mut missing = false;
    // The instruction under test can be the `HLT` itself.
    let halt = last.registers[EIP].wrapping_sub(u32::from(title != "hlt"));
    for _ in 0..STEPS {
        match cpu.step(&mut Port::new(board), false) {
            Event::Instruction | Event::Halted => {}
            Event::Interrupt(vector) => raised = Some(vector),
            Event::Missing => missing = true,
            Event::Shutdown => panic!("{title}: shutdown"),
        }
        // A repeated instruction stays where it is, a jump can go into its own
        // bytes, and one that ends the segment has the `HLT` beyond the limit.
        let eip = cpu.registers.eip;
        let own = (start..start + length).contains(&eip) && {
            let at = cpu.registers.seg[Seg::Cs as usize].base + eip;
            board.memory[at as usize] != HLT
        };
        if raised.is_some() || missing || halt == start || !(own || eip == LIMIT) {
            break;
        }
    }

    let mut report = String::new();
    let vector = exception.map(|(vector, _)| vector);
    if raised != vector {
        write!(report, " exception {raised:?}, not {vector:?};").unwrap();
    }
    if title == "hlt" && cpu.step(&mut Port::new(board), false) != Event::Halted {
        report.push_str(" no halt;");
    }
    let undefined = match vector {
        // `AAM` by zero comes from the divider too.
        Some(0) => DIVIDE,
        None if undefined == SCAN && last.registers[EFLAGS] & ZF != 0 => 0,
        _ => undefined,
    };
    let mut expected = last.registers;
    expected[EIP] = halt;
    let actual = store(&cpu);
    for (index, name) in REGISTERS.into_iter().enumerate() {
        let mask = match index {
            EFLAGS => FLAGS_DEFINED & !undefined,
            CS..=SS => 0xffff,
            _ => !0,
        };
        let (actual, expected) = (actual[index] & mask, expected[index] & mask);
        if actual != expected {
            write!(report, " {name} {actual:x}, not {expected:x};").unwrap();
        }
    }
    let flags = exception.map_or(u32::MAX, |(_, address)| address);
    memory(board, &first, &last, (flags, undefined), &mut report);
    if board.cycles != recorded {
        write!(report, " cycles {:x?}, not {recorded:x?};", board.cycles).unwrap();
    }
    if missing {
        Verdict::Missing
    } else if report.is_empty() {
        Verdict::Passed
    } else {
        Verdict::Failed(format!("{}: {title}:{report}", word(test)))
    }
}

/// Compare the memory and clear it for the next vector. `flags` is the address
/// of the flags on the stack, with their undefined bits.
fn memory(
    board: &mut Board,
    first: &Snapshot,
    last: &Snapshot,
    flags: (u32, u32),
    report: &mut String,
) {
    for (address, value) in first.bytes() {
        let actual = board.memory[address as usize];
        if actual != value && last.bytes().all(|(at, _)| at != address) {
            write!(report, " [{address:x}] {actual:x}, not the old {value:x};").unwrap();
        }
    }
    let [low, high, ..] = (!flags.1).to_le_bytes();
    for (address, value) in last.bytes() {
        let mask = match address.wrapping_sub(flags.0) {
            0 => low,
            1 => high,
            _ => 0xff,
        };
        let actual = board.memory[address as usize];
        if (actual ^ value) & mask != 0 {
            write!(report, " [{address:x}] {actual:x}, not {value:x};").unwrap();
        }
        // Whatever is not in the recording must be as it was.
        board.memory[address as usize] = UNLISTED;
    }
    for (address, _) in first.bytes() {
        board.memory[address as usize] = UNLISTED;
    }
    for address in &board.written {
        let listed = |snapshot: &Snapshot| snapshot.bytes().any(|(at, _)| at == *address);
        if board.memory[*address as usize] != UNLISTED && !listed(last) && !listed(first) {
            write!(report, " wrote [{address:x}];").unwrap();
        }
        board.memory[*address as usize] = UNLISTED;
    }
}

/// Passed, failed and missing vectors of a file, and the first failure.
fn run(board: &mut Board, name: &str, content: &[u8], every: bool) -> ([usize; 3], String) {
    let opcode = name.trim_start_matches("67").trim_start_matches("66");
    let undefined = UNDEFINED
        .iter()
        .filter(|(prefix, _)| opcode == *prefix)
        .fold(0, |all, (_, flags)| all | flags);
    let mut counts = [0; 3];
    let mut example = String::new();
    for (kind, content) in chunks(content) {
        if kind != b"TEST" {
            continue;
        }
        let verdict = if PREFETCHED.contains(&(name, word(content))) {
            Verdict::Skipped
        } else {
            check(board, content, undefined)
        };
        let verdict = match verdict {
            Verdict::Missing if !MISSING.contains(&opcode) => {
                Verdict::Failed(format!("{}: not executed", word(content)))
            }
            other => other,
        };
        match verdict {
            Verdict::Passed => counts[0] += 1,
            Verdict::Failed(text) => {
                if every {
                    println!("{name} {text}");
                }
                if counts[1] == 0 {
                    example = text;
                }
                counts[1] += 1;
            }
            Verdict::Skipped | Verdict::Missing => counts[2] += 1,
        }
    }
    assert_ne!(counts, [0; 3], "{name} has no vectors");
    (counts, example)
}

#[test]
#[ignore = "needs the 80386 vectors in the folder I386_VECTORS"]
fn real_mode_vectors() {
    let folder = env::var_os("I386_VECTORS").expect("I386_VECTORS names the folder");
    let filter = env::var("I386_FILTER").unwrap_or_default();
    let every = env::var_os("I386_EVERY").is_some();
    let mut files: Vec<(String, PathBuf)> = fs::read_dir(folder)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name()?.to_str()?.strip_suffix(".MOO")?;
            name.starts_with(&filter)
                .then(|| (name.to_owned(), path.clone()))
        })
        .collect();
    assert!(!files.is_empty(), "no .MOO file in the folder");
    files.sort();
    files.reverse();
    let files = Mutex::new(files);
    let results = Mutex::new(Vec::new());
    thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().map_or(1, |n| n.get().min(8)) {
            scope.spawn(|| {
                let mut board = Board {
                    memory: vec![UNLISTED; MEMORY],
                    written: Vec::new(),
                    cycles: Vec::new(),
                };
                loop {
                    let Some((name, path)) = files.lock().unwrap().pop() else {
                        break;
                    };
                    let result = run(&mut board, &name, &fs::read(path).unwrap(), every);
                    results.lock().unwrap().push((name, result));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort();
    let mut total = [0; 3];
    println!(
        "{:12} {:>7} {:>7} {:>7}",
        "opcode", "passed", "failed", "missing"
    );
    for (name, ([passed, failed, missing], example)) in &results {
        println!("{name:12} {passed:7} {failed:7} {missing:7}  {example}");
        for (sum, count) in total.iter_mut().zip([passed, failed, missing]) {
            *sum += count;
        }
    }
    let [passed, failed, missing] = total;
    println!("{:12} {passed:7} {failed:7} {missing:7}", "total");
    assert_eq!(failed, 0, "vectors failed");
}
