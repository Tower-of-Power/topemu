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
//! passed, failed, and skipped: the vectors listed here as known not to work. With
//! `I386_EVERY=1` it also lists every failure, not only the first.
//!
//! # What a vector compares
//!
//! Every register, the defined bits of the flags, every byte of memory that
//! the recording lists, and that no other byte changed. The recording ends
//! with a `HLT`, which the harness does not run: it counts in the expected
//! `EIP` only. The data and port cycles of the bus are compared too: their
//! order, kind, address and width, and what goes out to a port.
//!
//! The report also counts the vectors with the recorded clocks up to the bus
//! cycle of the `HLT`, and those with every instruction fetch at its recorded
//! clock and address. They do not decide whether a vector passes: the counts
//! are those of the SX, and the 386EX has others for some instructions. The
//! last column is the most common difference in clocks.
//!
//! # Format
//!
//! A file is a list of chunks: a name of four characters, a little-endian
//! length, and the content. `TEST` chunks contain an index and more chunks:
//! `NAME`, `INIT` and `FINA` with `RG32` and `RAM `, `EXCP` and `HASH`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;
use std::{env, fs, thread};

use top_i386::regs::{FLAGS_DEFINED, gpr};
use top_i386::{Bus, Cpu, Event, LONGEST_STEP, Port, Purpose, Reply, Seg};

/// Vectors that their author has withdrawn. They count as skipped.
const REVOKED: [&str; 1] = ["8abbbc61a5866292b0bc816660d7b334bea7962a"];

/// Longest repeated instruction: the recordings keep `CX` below 128.
const STEPS: usize = 200;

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
    /// Clock and address of each instruction fetch.
    fetches: Vec<(u32, u32)>,
    /// Clocks before the current step.
    clock: u32,
    /// Bus calls of the current step.
    calls: usize,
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

const FETCH: u8 = 4;
const HALT: u8 = 5;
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
    const FETCH_UNIT: u32 = 4;

    fn read(&mut self, address: u32, word: bool, purpose: Purpose, clock: u32) -> Reply {
        self.calls += 1;
        if purpose == Purpose::Fetch {
            self.fetches.push((self.clock + clock, address));
        } else {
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
        self.calls += 1;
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
        self.calls += 1;
        self.log(PORT_READ, port, word, 0);
        let value = if port == 0x22 { 0x427f } else { 0xffff };
        Reply { value, wait: 0 }
    }

    fn port_out(&mut self, port: u32, value: u16, word: bool, _: u32) -> u32 {
        self.calls += 1;
        self.log(PORT_WRITE, port, word, value);
        0
    }

    fn hold_allowed(&mut self, _: bool, _: u32) {
        self.calls += 1;
    }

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

/// Clock and address of the instruction fetches of a `CYCL` record, and the
/// clock of the halt.
fn timeline(clocks: &[u8]) -> (Vec<(u32, u32)>, u32) {
    let (mut fetches, mut halt) = (Vec::new(), 0);
    for (index, clock) in clocks.chunks_exact(15).enumerate() {
        match (clock[0] & 1, clock[11]) {
            (1, FETCH) => fetches.push((u32::try_from(index).unwrap(), word(&clock[1..]))),
            (1, HALT) => halt = u32::try_from(index).unwrap(),
            _ => {}
        }
    }
    (fetches, halt)
}

fn step(cpu: &mut Cpu, board: &mut Board) -> Event {
    board.calls = 0;
    let mut port = Port::new(board);
    let event = cpu.step(&mut port, false);
    let clocks = port.clock();
    assert!(cpu.valid());
    assert!(board.calls <= LONGEST_STEP, "{} calls", board.calls);
    board.clock += clocks;
    event
}

enum Verdict {
    /// With the difference in clocks, and whether the fetches are the same.
    Passed(i64, bool),
    /// One of [`REVOKED`].
    Skipped,
    Failed(String),
}

fn check(board: &mut Board, test: &[u8]) -> Verdict {
    let (mut first, mut last) = (&[][..], &[][..]);
    let (mut exception, mut title) = (None, "");
    let mut recorded = Vec::new();
    let mut time = (Vec::new(), 0);
    let mut length = 0;
    for (name, content) in chunks(&test[4..]) {
        match name {
            b"NAME" => title = std::str::from_utf8(&content[4..]).unwrap(),
            b"BYTS" => length = word(content),
            b"INIT" => first = content,
            b"FINA" => last = content,
            b"EXCP" => exception = Some(content[0]),
            b"CYCL" => {
                recorded = data_cycles(&content[4..]);
                time = timeline(&content[4..]);
            }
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
    board.fetches.clear();
    board.clock = 0;
    let mut cpu = load(&first.registers);
    let start = cpu.registers.eip;
    let mut raised = None;
    let mut missing = false;
    // The instruction under test can be the `HLT` itself.
    let halt = last.registers[EIP].wrapping_sub(u32::from(title != "hlt"));
    for _ in 0..STEPS {
        match step(&mut cpu, board) {
            Event::Instruction | Event::Halted => {}
            Event::Interrupt(vector) => raised = Some(vector),
            Event::Missing(_) => missing = true,
            Event::Shutdown => panic!("{title}: shutdown"),
        }
        // A repeated instruction stays where it is and can overwrite the `HLT`
        // that the processor has already fetched. A jump can go into its own
        // bytes, and one that ends the segment has the `HLT` beyond the limit.
        let eip = cpu.registers.eip;
        let own = (start..start + length).contains(&eip) && {
            let at = cpu.registers.seg[Seg::Cs as usize].base + eip;
            board.memory[at as usize] != HLT
        };
        if raised.is_some() || missing || eip == halt || !(own || eip == LIMIT) {
            break;
        }
    }

    let mut report = String::new();
    if raised != exception {
        write!(report, " exception {raised:?}, not {exception:?};").unwrap();
    }
    if title != "hlt" {
        // Only for its clocks.
        step(&mut cpu.clone(), board);
    }
    if title == "hlt" && step(&mut cpu, board) != Event::Halted {
        report.push_str(" no halt;");
    }
    let mut expected = last.registers;
    expected[EIP] = halt;
    let actual = store(&cpu);
    for (index, name) in REGISTERS.into_iter().enumerate() {
        let mask = match index {
            EFLAGS => FLAGS_DEFINED,
            CS..=SS => 0xffff,
            _ => !0,
        };
        let (actual, expected) = (actual[index] & mask, expected[index] & mask);
        if actual != expected {
            write!(report, " {name} {actual:x}, not {expected:x};").unwrap();
        }
    }
    memory(board, &first, &last, &mut report);
    if board.cycles != recorded {
        write!(report, " cycles {:x?}, not {recorded:x?};", board.cycles).unwrap();
    }
    if missing {
        Verdict::Failed(format!("{}: not executed", word(test)))
    } else if report.is_empty() {
        let clocks = i64::from(board.clock) - i64::from(time.1);
        Verdict::Passed(clocks, board.fetches == time.0)
    } else {
        Verdict::Failed(format!("{}: {title}:{report}", word(test)))
    }
}

/// Compare the memory and clear it for the next vector.
fn memory(board: &mut Board, first: &Snapshot, last: &Snapshot, report: &mut String) {
    for (address, value) in first.bytes() {
        let actual = board.memory[address as usize];
        if actual != value && last.bytes().all(|(at, _)| at != address) {
            write!(report, " [{address:x}] {actual:x}, not the old {value:x};").unwrap();
        }
    }
    for (address, value) in last.bytes() {
        let actual = board.memory[address as usize];
        if actual != value {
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

/// Passed, failed and skipped vectors of a file, those with the recorded
/// clocks and fetches, and the first failure or the usual difference in clocks.
fn run(board: &mut Board, name: &str, content: &[u8], every: bool) -> ([usize; 5], String) {
    let mut counts = [0; 5];
    let mut differences = BTreeMap::new();
    let mut example = String::new();
    for (kind, content) in chunks(content) {
        if kind != b"TEST" {
            continue;
        }
        match check(board, content) {
            Verdict::Passed(difference, fetches) => {
                counts[0] += 1;
                counts[3] += usize::from(difference == 0);
                counts[4] += usize::from(fetches);
                *differences.entry(difference).or_insert(0) += 1;
            }
            Verdict::Failed(text) => {
                if every {
                    println!("{name} {text}");
                }
                if counts[1] == 0 {
                    example = text;
                }
                counts[1] += 1;
            }
            Verdict::Skipped => counts[2] += 1,
        }
    }
    assert_ne!(counts, [0; 5], "{name} has no vectors");
    let usual = differences.iter().max_by_key(|(_, count)| **count);
    if let Some((difference, count)) = usual
        && counts[1] == 0
    {
        example = format!("{difference:+} in {count}");
    }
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
                    fetches: Vec::new(),
                    clock: 0,
                    calls: 0,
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
    let mut total = [0; 5];
    println!(
        "{:12} {:>7} {:>7} {:>7} {:>7} {:>7}",
        "opcode", "passed", "failed", "skipped", "clocks", "fetches"
    );
    for (name, (counts, example)) in &results {
        let [passed, failed, skipped, clocks, fetches] = counts;
        println!("{name:12} {passed:7} {failed:7} {skipped:7} {clocks:7} {fetches:7}  {example}");
        for (sum, count) in total.iter_mut().zip(counts) {
            *sum += count;
        }
    }
    let [passed, failed, skipped, clocks, fetches] = total;
    println!(
        "{:12} {passed:7} {failed:7} {skipped:7} {clocks:7} {fetches:7}",
        "total"
    );
    assert_eq!(failed, 0, "vectors failed");
}
