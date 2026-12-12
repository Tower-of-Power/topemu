// SPDX-License-Identifier: MPL-2.0
//! Randomized robustness test of the File reader (reference 174 O8 and O11).
//!
//! It takes valid images of several machines, perturbs them the way a
//! damaged or hand-edited file would be, repairs every chunk checksum and
//! loads the result. A refusal must leave the machine as it was. An image
//! that loads must run to its target under Play and under Exact within a
//! timeout, without a panic or a debug assertion, and both modes must end
//! in the same state. A device stop both modes reach at one cut in one
//! state is a defined outcome, counted apart. The sweep checks that no
//! valid image is refused, and the last test that Play and Exact save one
//! image at valid cuts.
//!
//! CI runs a small budget. The environment selects a larger one:
//!
//! | variable | meaning | default |
//! |---|---|---|
//! | `TOP_FILE_ROBUSTNESS_ITERS` | perturbed images | 1000 |
//! | `TOP_FILE_ROBUSTNESS_SEED` | first seed; one iteration is a function of seed and index | 1 |
//! | `TOP_FILE_ROBUSTNESS_FROM` | first iteration, to replay a finding | 0 |
//! | `TOP_FILE_ROBUSTNESS_TIMEOUT_MS` | wall-clock limit for one image's two runs | 60000 |
//! | `TOP_FILE_ROBUSTNESS_OUT` | directory for failing images | none |
//! | `TOP_FILE_ROBUSTNESS_SPAN` | longest run after a load, in ticks; up to 2000000 | 20000 |
//! | `TOP_FILE_ROBUSTNESS_RARE` | steps that look for rare states per workload | 1500 |
//! | `TOP_FILE_ROBUSTNESS_SWEEP` | scale of the valid-cut sweep, in hundreds of edges; from 20, Z80 INT windows of every workload, one per 20 | 2 |
//! | `TOP_FILE_ROBUSTNESS_PAIRS` | base cuts per workload for the Play/Exact image test | 3 |
//! | `TOP_FILE_ROBUSTNESS_ONLY` | comma-separated workload names | all |
//! | `TOP_MD_TESTROM_DIR` | adds the assembled workloads | none |
//!
//! A hung run cannot be interrupted, so the watchdog prints the finding and
//! ends the process with status 86.
extern crate std;

use super::{Board, Md, MdMachine, System};
use crate::md::tests::support;
use crate::{InputEvent, Inspect, Play, PortId, RunOutcome, Silent, TableKind};
use alloc::{format, string::String, vec, vec::Vec};
use core::cell::{Cell, RefCell};
use core::fmt::Write as _;
use core::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::{env, eprintln, fs, panic, path::PathBuf, println, thread, time::Duration};
use top_bus::{CycleKind, RecordPhase};
use top_state::{Stateful, file::FileMachine, xxh64};
use top_time::Time;

// ---------------------------------------------------------------- workloads

struct Workload {
    name: &'static str,
    board: Board,
    rom: Vec<u8>,
    start: u64,
}

fn port(rom: &mut Vec<u8>, address: u32, words: &[u16]) {
    for &word in words {
        support::write(rom, address, word, true);
    }
}

/// The `video` workloads of the File replay gate: mode 5 with the display
/// on, then a loop of 68000-to-VRAM DMA or of data-port reads.
fn video(read: bool) -> Vec<u8> {
    const CONTROL: u32 = 0x00c0_0004;
    const DATA: u32 = 0x00c0_0000;
    let mut rom = support::header();
    port(
        &mut rom,
        CONTROL,
        &[
            0x8004, 0x8154, 0x8230, 0x8407, 0x857c, 0x8700, 0x8b00, 0x8c81, 0x8d3f, 0x8f02, 0x9001,
            0xc000, 0x0000,
        ],
    );
    port(&mut rom, DATA, &[0x0000, 0x0eee, 0x00e0, 0x0e00, 0x000e]);
    port(&mut rom, CONTROL, &[0x4000, 0x0010]);
    port(&mut rom, DATA, &[0x0003, 0x0005]);
    port(&mut rom, CONTROL, &[0x4020, 0x0000]);
    port(&mut rom, DATA, &[0x1234, 0x4321, 0x1122, 0x3344].repeat(2));
    for plane in [0x4000, 0x6000] {
        port(&mut rom, CONTROL, &[plane, 0x0003]);
        port(&mut rom, DATA, &[0x0001; 6]);
    }
    let dma = |len: u16| [0x9300 | len, 0x9400, 0x9580, 0x9600, 0x9700, 0x4400, 0x0080];
    if read {
        port(&mut rom, CONTROL, &dma(8));
        port(&mut rom, CONTROL, &[0x0400, 0x0000]);
    }
    let start = rom.len();
    if read {
        support::emit(&mut rom, &[0x3039, 0x00c0, 0x0000, 0xd179, 0x00ff, 0x0002]);
    } else {
        port(&mut rom, CONTROL, &dma(0x60));
    }
    support::emit(&mut rom, &[0x5279, 0x00ff, 0x0000]);
    branch_back(&mut rom, start);
    rom
}

fn branch_back(rom: &mut Vec<u8>, to: usize) {
    let back = u16::try_from(rom.len() + 2 - to).unwrap();
    support::emit(rom, &[0x6000, back.wrapping_neg()]);
}

/// A ROM with a full vector table. `body` emits the program at $100 and
/// returns the address its loop restarts at. Ordinary exceptions count and
/// return; group 0 exceptions drop their frame and restart the loop.
fn vectored(body: impl FnOnce(&mut Vec<u8>) -> usize) -> Vec<u8> {
    let mut rom = support::header();
    let restart = u32::try_from(body(&mut rom)).unwrap();
    let ordinary = u32::try_from(rom.len()).unwrap();
    support::emit(&mut rom, &[0x5279, 0x00ff, 0x0006, 0x4e73]);
    let group0 = u32::try_from(rom.len()).unwrap();
    let [a, b, c, d] = restart.to_be_bytes();
    support::emit(
        &mut rom,
        &[
            0x4ff9,
            0x00ff,
            0xfff0,
            0x4ef9,
            u16::from_be_bytes([a, b]),
            u16::from_be_bytes([c, d]),
        ],
    );
    for vector in 2..64 {
        let target = if vector < 4 { group0 } else { ordinary };
        rom[vector * 4..vector * 4 + 4].copy_from_slice(&target.to_be_bytes());
    }
    rom
}

fn z80_program(halt: bool) -> Vec<u8> {
    let mut program = vec![
        0xf3, 0xed, 0x56, 0x31, 0x00, 0x20, 0xfb, // DI / IM 1 / LD SP / EI
        0x3e, 0x9f, 0x32, 0x11, 0x7f, // PSG
        0x3a, 0x00, 0x80, // banked read
        0x32, 0x00, 0x60, // bank register
        0x3e, 0x2a, 0x32, 0x00, 0x40, // YM address
        0x3a, 0x00, 0x40, // YM status
        0xd3, 0x10, 0xdb, 0x10, // OUT / IN
        0x21, 0x00, 0x10, 0x11, 0x00, 0x11, 0x01, 0x08, 0x00, 0xed, 0xb0, // LDIR
        0x06, 0x03, 0x10, 0xfe, // DJNZ
        0x3a, 0x04, 0x7f, // VDP status
    ];
    program.push(if halt { 0x76 } else { 0x00 });
    let back = 7_u8.wrapping_sub(u8::try_from(program.len() + 2).unwrap());
    program.extend_from_slice(&[0x18, back]);
    program.resize(0x38, 0);
    program.extend_from_slice(&[0xf5, 0x3e, 0x01, 0x32, 0x00, 0x12, 0xf1, 0xfb, 0xed, 0x4d]);
    program
}

fn workload(name: &'static str, rom: Vec<u8>, start: u64) -> Workload {
    Workload {
        name,
        board: Board {
            pal: name.ends_with("-pal"),
            ..Board::EARLY_NTSC
        },
        rom,
        start,
    }
}

/// The in-memory workloads of the File replay gate, then programs with
/// long internal waits, exceptions, the RESET instruction, interrupts out
/// of STOP, a full FIFO, a DMA that turns unsupported under a scheduled
/// data-port write, and Z80 traffic with bus requests, HALT and Z80
/// resets. With `TOP_MD_TESTROM_DIR`, the assembled workloads follow.
fn workloads() -> Vec<Workload> {
    let mut out = Vec::new();
    for name in ["idle", "main", "both", "inline", "inline-pal"] {
        let mut rom = support::header();
        if matches!(name, "both" | "inline" | "inline-pal") {
            support::sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
        }
        if name.starts_with("inline") {
            support::write(&mut rom, 0x00c0_0011, 0x84, false);
            support::write(&mut rom, 0x00c0_0011, 0x90, false);
        }
        if name == "idle" {
            support::emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
        } else {
            support::emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
        }
        out.push(workload(name, rom, 32_000));
    }
    out.push(workload("video", video(false), 32_000));
    out.push(workload("video-read", video(true), 32_000));
    out.push(workload("x-exc", vectored(exceptions), 32_000));
    out.push(workload("x-irq", vectored(interrupts_out_of_stop), 32_000));
    out.push(workload("x-fifo", vectored(full_fifo), 32_000));
    // The sweep from the start covers the write's window.
    out.push(workload("x-fill-wide", fill_then_wide(), 5_850));
    for (name, halt, reset) in [
        ("x-z80io", false, false),
        ("x-z80int", true, false),
        ("x-z80rst", false, true),
    ] {
        let rom = vectored(|rom| z80_traffic(rom, halt, reset));
        out.push(workload(name, rom, 400_000));
    }
    if let Some(dir) = env::var_os("TOP_MD_TESTROM_DIR") {
        for name in [
            "full-machine",
            "ordinary",
            "game",
            "dma",
            "game-h32",
            "game-pal",
            "refresh",
            "z80-bank",
            "vdp-blank",
        ] {
            let rom = fs::read(PathBuf::from(&dir).join(format!("{name}.bin"))).unwrap();
            out.push(workload(name, rom, 50_000_000));
        }
    }
    if let Ok(only) = env::var("TOP_FILE_ROBUSTNESS_ONLY") {
        out.retain(|w| only.split(',').any(|name| name == w.name));
    }
    out
}

fn exceptions(rom: &mut Vec<u8>) -> usize {
    let top = rom.len();
    support::emit(
        rom,
        &[
            0x723f, 0xe3a0, // MOVEQ #63,D1 / ASL.L D1,D0
            0x203c, 0x1234, 0x5678, // MOVE.L #,D0
            0x80fc, 0x0003, // DIVU #3,D0
            0xc0fc, 0xffff, // MULU #$FFFF,D0
            0x4af9, 0x00ff, 0x0010, // TAS $FF0010
            0x48e7, 0xfffe, 0x4cdf, 0x7fff, // MOVEM out and back
            0x4e40, // TRAP #0
            0x80fc, 0x0000, // DIVU #0
            0x4e70, // RESET
            0x5279, 0x00ff, 0x0000, // ADDQ.W #1
            0x3039, 0x00ff, 0x0001, // address error
        ],
    );
    branch_back(rom, top);
    top
}

fn interrupts_out_of_stop(rom: &mut Vec<u8>) -> usize {
    for word in [0x8014, 0x8174, 0x8a08, 0x8c81] {
        support::write(rom, 0x00c0_0004, word, true);
    }
    support::emit(rom, &[0x46fc, 0x2000]);
    let top = rom.len();
    support::emit(rom, &[0x4e72, 0x2000, 0x5279, 0x00ff, 0x0000]);
    branch_back(rom, top);
    top
}

fn full_fifo(rom: &mut Vec<u8>) -> usize {
    for word in [0x8004, 0x8174, 0x8c81, 0x8f02, 0x4000, 0x0000] {
        support::write(rom, 0x00c0_0004, word, true);
    }
    support::emit(rom, &[0x46fc, 0x2000, 0x41f9, 0x00c0, 0x0000]);
    let top = rom.len();
    support::emit(rom, &[0x3080; 12]);
    support::emit(rom, &[0x5279, 0x00ff, 0x0000]);
    branch_back(rom, top);
    top
}

/// A DMA fill, then 128K mode, then a data-port write that is granted
/// while the fill runs. A DMA slot between the write's grant and its effect
/// makes the fill unsupported, which the write does not wait for: from
/// 5911 to 5964 a cut holds a scheduled write and an unsupported DMA.
fn fill_then_wide() -> Vec<u8> {
    let mut rom = support::header();
    port(
        &mut rom,
        0x00c0_0004,
        &[0x8154, 0x8f02, 0x9301, 0x9400, 0x9780, 0x4000, 0x0080],
    );
    port(&mut rom, 0x00c0_0000, &[0x1100]);
    // LEA $C00004,A1 / LEA $C00000,A0 / MOVE.W #$81D4,(A1) / 10 NOPs /
    // MOVE.W D0,(A0) / BRA.S *
    support::emit(
        &mut rom,
        &[
            0x43f9, 0x00c0, 0x0004, 0x41f9, 0x00c0, 0x0000, 0x32bc, 0x81d4,
        ],
    );
    support::emit(&mut rom, &[0x4e71; 10]);
    support::emit(&mut rom, &[0x3080, 0x60fe]);
    rom
}

fn z80_traffic(rom: &mut Vec<u8>, halt: bool, reset: bool) -> usize {
    support::write(rom, 0x00c0_0004, 0x8174, true);
    support::sound_boot(rom, &z80_program(halt));
    let top = rom.len();
    support::emit(rom, &[0x5279, 0x00ff, 0x0000]);
    support::emit(rom, &[0x7228, 0x51c9, 0xfffe]); // delay
    support::write(rom, 0x00a1_1100, 0x100, true);
    // BTST #0,$A11100 / BNE.S
    support::emit(rom, &[0x0839, 0x0000, 0x00a1, 0x1100, 0x66f6]);
    support::emit(rom, &[0x1039, 0x00a0, 0x1000]); // MOVE.B $A01000,D0
    support::write(rom, 0x00a0_1001, 0x55, false);
    support::write(rom, 0x00a1_1100, 0, true);
    if reset {
        support::emit(rom, &[0x7214, 0x51c9, 0xfffe]);
        support::write(rom, 0x00a1_1200, 0, true);
        support::emit(rom, &[0x7210, 0x51c9, 0xfffe]);
        support::write(rom, 0x00a1_1200, 0x100, true);
    }
    branch_back(rom, top);
    top
}

fn open(w: &Workload, id: u64) -> System<Md> {
    support::machine(w.board, &w.rom, id)
}

fn run(md: &mut System<Md>, edge: u64) {
    let at = Time::md(edge);
    assert_eq!(
        md.run_until(&mut Play, at, &mut md.slot()),
        RunOutcome::Reached(at)
    );
}

fn hash(md: &mut System<Md>) -> u64 {
    let (mut scratch, mut cache) = md.hash_tools();
    md.state_hash(&mut scratch, &mut cache).unwrap()
}

/// `SplitMix64`: deterministic and independent of the platform.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn index(&mut self, n: usize) -> usize {
        usize::try_from(self.below(n as u64)).unwrap()
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.index(items.len())]
    }
}

fn setting(name: &str, default: u64) -> u64 {
    env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

// ------------------------------------------------------------------ images

/// File framing (`docs/specs/STATE-FILE-FORMAT.md`): a 22-byte header,
/// then chunks of a 23-byte header, the payload and an XXH64 over both.
const FILE_HEADER: usize = 22;
const CHUNK_HEADER: usize = 23;
const SUM: usize = 8;

#[derive(Clone)]
struct Chunk(Vec<u8>);

impl Chunk {
    fn key(&self) -> &[u8] {
        &self.0[..9]
    }

    fn tag(&self) -> &[u8] {
        &self.0[..4]
    }

    fn is_scalars(&self) -> bool {
        self.0[8] == 1
    }

    fn payload(&self) -> Range<usize> {
        CHUNK_HEADER..self.0.len() - SUM
    }

    fn repair(&mut self) {
        let end = self.0.len() - SUM;
        let sum = xxh64(0, &self.0[..end]);
        self.0[end..].copy_from_slice(&sum.to_be_bytes());
    }

    fn name(&self) -> String {
        let [tag @ .., kind] = <[u8; 9]>::try_from(self.key()).unwrap();
        format!(
            "{}@{:02x}{:02x}{:02x}{:02x}/{kind}",
            String::from_utf8_lossy(&tag[..4]),
            tag[4],
            tag[5],
            tag[6],
            tag[7]
        )
    }
}

#[derive(Clone)]
struct Image {
    header: Vec<u8>,
    chunks: Vec<Chunk>,
}

impl Image {
    fn parse(bytes: &[u8]) -> Self {
        let mut rest = &bytes[FILE_HEADER..];
        let mut chunks = Vec::new();
        while !rest.is_empty() {
            let len = u32::from_be_bytes(rest[19..23].try_into().unwrap());
            let total = CHUNK_HEADER + usize::try_from(len).unwrap() + SUM;
            chunks.push(Chunk(rest[..total].to_vec()));
            rest = &rest[total..];
        }
        Self {
            header: bytes[..FILE_HEADER].to_vec(),
            chunks,
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = self.header.clone();
        for chunk in &self.chunks {
            out.extend_from_slice(&chunk.0);
        }
        out
    }

    /// The identity chunk ends with the cut.
    fn cut(&self) -> u64 {
        let identity = &self.chunks[0].0;
        let end = identity.len() - SUM;
        u64::from_be_bytes(identity[end - 8..end].try_into().unwrap())
    }
}

/// One encoded scalar value: its bytes in the chunk, its wire type and its
/// field ids from the chunk root.
#[derive(Clone)]
struct Leaf {
    at: Range<usize>,
    wire: u8,
    path: String,
}

const WIRE_TIME: u8 = 4;
const WIRE_BOOL: u8 = 9;
const WIRE_ARRAY: u8 = 10;
const WIRE_OPTION: u8 = 11;
const WIRE_STRUCT: u8 = 12;

/// Walk a struct encoding: `(id:u16 wire:u8 len:u32 bytes)*` in ascending
/// id. Arrays and options are searched for nested structs by trial;
/// otherwise they are opaque values.
fn walk(bytes: &[u8], base: usize, path: &str, out: &mut Vec<Leaf>) -> bool {
    let mut at = 0;
    let mut last = 0_u16;
    let mut found = Vec::new();
    while at < bytes.len() {
        if bytes.len() - at < 7 {
            return false;
        }
        let id = u16::from_be_bytes([bytes[at], bytes[at + 1]]);
        let wire = bytes[at + 2];
        let len = usize::try_from(u32::from_be_bytes(
            bytes[at + 3..at + 7].try_into().unwrap(),
        ))
        .unwrap();
        if id <= last || !(1..=15).contains(&wire) || len > bytes.len() - at - 7 {
            return false;
        }
        last = id;
        let value = at + 7;
        let here = format!("{path}.{id}");
        let inner = &bytes[value..value + len];
        let nested = match wire {
            WIRE_STRUCT => walk(inner, base + value, &here, &mut found),
            WIRE_ARRAY => walk_array(inner, base + value, &here, &mut found),
            WIRE_OPTION if len > 8 => {
                found.push(Leaf {
                    at: base + value..base + value + 1,
                    wire: WIRE_BOOL,
                    path: format!("{here}?"),
                });
                if !walk(&inner[1..], base + value + 1, &here, &mut found) {
                    found.push(Leaf {
                        at: base + value + 1..base + value + len,
                        wire: if len == 9 { WIRE_TIME } else { 0 },
                        path: here.clone(),
                    });
                }
                true
            }
            _ => false,
        };
        if !nested {
            found.push(Leaf {
                at: base + value..base + value + len,
                wire,
                path: here,
            });
        }
        at = value + len;
    }
    out.extend(found);
    true
}

/// An array of structs: every element starts at field id 1 and all have
/// one length.
fn walk_array(bytes: &[u8], base: usize, path: &str, out: &mut Vec<Leaf>) -> bool {
    if bytes.len() < 7 || bytes[..2] != [0, 1] {
        return false;
    }
    for size in 7..=bytes.len() {
        if bytes.len() % size != 0 {
            continue;
        }
        let mut found = Vec::new();
        if bytes.chunks(size).enumerate().all(|(i, element)| {
            walk(
                element,
                base + i * size,
                &format!("{path}[{i}]"),
                &mut found,
            )
        }) {
            out.extend(found);
            return true;
        }
    }
    false
}

fn leaves(chunk: &Chunk) -> Vec<Leaf> {
    let range = chunk.payload();
    let mut out = Vec::new();
    if !chunk.is_scalars() || !walk(&chunk.0[range.clone()], range.start, "", &mut out) {
        out.clear();
    }
    out
}

// ------------------------------------------------------------------ corpus

struct Base {
    image: Image,
    leaves: Vec<Vec<Leaf>>,
    cut: u64,
    rare: bool,
}

/// States that few cuts land on: the DMA master live, a posted request, an
/// abandoned record, the RESET instruction's pin cycle.
fn rare_states(md: &System<Md>) -> u8 {
    let board = md.machine.sys.seed().island.board;
    let records = &board.transactions;
    let main = &records[0];
    u8::from(records[2].phase() != RecordPhase::Idle)
        | u8::from(
            records[..2]
                .iter()
                .any(|r| r.phase() == RecordPhase::Posted),
        ) << 1
        | u8::from(records.iter().any(top_bus::Transaction::is_abandoned)) << 2
        | u8::from(main.phase() != RecordPhase::Idle && main.req().kind == CycleKind::Pin) << 3
}

fn snapshot(md: &System<Md>, tools: &mut super::MdFileTools, buffer: &mut [u8]) -> Base {
    let n = md.save_file(buffer, tools).unwrap();
    let image = Image::parse(&buffer[..n]);
    Base {
        cut: image.cut(),
        leaves: image.chunks.iter().map(leaves).collect(),
        image,
        rare: rare_states(md) != 0,
    }
}

/// Valid images of one workload: early cuts, cuts after the start, cuts
/// on both sides of host reset pulses, and cuts in rare states.
fn corpus(w: &Workload, seed: u64, rare_steps: u64) -> Vec<Base> {
    let mut md = open(w, 1);
    let mut tools = md.file_tools(0).unwrap();
    let mut buffer = vec![0; tools.size_bound()];
    let mut rng = Rng(xxh64(seed, w.name.as_bytes()));
    md.submit_input(Time::md(w.start + 150_000), PortId::One, InputEvent::Pad(3))
        .unwrap();
    let mut bases = Vec::new();
    let mut early: Vec<u64> = (0..6)
        .map(|_| 1 + rng.below(w.start.min(2_000_000)))
        .collect();
    early.sort_unstable();
    early.dedup();
    for edge in early {
        run(&mut md, edge);
        bases.push(snapshot(&md, &mut tools, &mut buffer));
    }
    run(&mut md, w.start);
    let mut edge = w.start;
    for _ in 0..10 {
        edge += 1 + rng.below(40_000);
        run(&mut md, edge);
        bases.push(snapshot(&md, &mut tools, &mut buffer));
    }
    for length in [30, 900, 20_000] {
        let assert_at = edge + 200 + rng.below(3000);
        let length = length + rng.below(60);
        md.submit_reset(Time::md(assert_at), true).unwrap();
        md.submit_reset(Time::md(assert_at + length), false)
            .unwrap();
        for at in [
            assert_at - 1 - rng.below(150),
            assert_at + 1 + rng.below(length.min(400)),
            assert_at + length + 1 + rng.below(300),
            assert_at + length + 400 + rng.below(3000),
        ] {
            if at > edge {
                edge = at;
                run(&mut md, edge);
                bases.push(snapshot(&md, &mut tools, &mut buffer));
            }
        }
    }
    let mut taken = [0_u8; 4];
    for _ in 0..rare_steps {
        edge += 1 + rng.below(23);
        run(&mut md, edge);
        let state = rare_states(&md);
        let mut take = false;
        for (bit, count) in taken.iter_mut().enumerate() {
            if state & (1 << bit) != 0 && *count < 4 {
                *count += 1;
                take = true;
            }
        }
        if take {
            bases.push(snapshot(&md, &mut tools, &mut buffer));
        }
    }
    bases
}

// --------------------------------------------------------------- mutation

/// A scalar chunk, weighted towards the composition and the CPUs.
fn scalar_chunk(base: &Base, rng: &mut Rng) -> usize {
    let wanted: &[u8] = match rng.below(100) {
        0..45 => b"MD  ",
        45..62 => b"M68K",
        62..79 => b"Z80 ",
        79..89 => b"MACH",
        _ => b"",
    };
    let scalars: Vec<usize> = (0..base.image.chunks.len())
        .filter(|&i| !base.leaves[i].is_empty())
        .collect();
    let preferred: Vec<usize> = scalars
        .iter()
        .copied()
        .filter(|&i| base.image.chunks[i].tag() == wanted)
        .collect();
    *rng.pick(if preferred.is_empty() {
        &scalars
    } else {
        &preferred
    })
}

fn read_int(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |value, byte| (value << 8) | u64::from(*byte))
}

fn write_int(bytes: &mut [u8], value: u64) {
    let n = bytes.len();
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = (value >> (8 * (n - 1 - i))).to_le_bytes()[0];
    }
}

/// A plausible wrong value: off by CPU periods, at or near the cut, zero,
/// all ones, a flipped bit or anything.
fn tweak(value: u64, width: usize, cut: u64, rng: &mut Rng) -> u64 {
    let mask = if width == 8 {
        u64::MAX
    } else {
        (1 << (8 * width)) - 1
    };
    let delta = *rng.pick(&[
        1, 1, 2, 3, 4, 7, 7, 14, 15, 15, 30, 21, 28, 105, 210, 126, 2688,
    ]);
    let k = 1 + rng.below(40);
    (match rng.below(16) {
        0 | 1 => value.wrapping_add(delta),
        2 | 3 => value.wrapping_sub(delta),
        4 => value.wrapping_add(delta * k),
        5 => value.wrapping_sub(delta * k),
        6 => value ^ (1 << rng.below(8 * width as u64)),
        7 => 0,
        8 => mask,
        9 => cut,
        10 => cut.wrapping_add(rng.below(300)),
        11 => cut.wrapping_sub(1 + rng.below(300)),
        12 => rng.below(4),
        13 => value.wrapping_add(1),
        14 => value.wrapping_sub(1),
        _ => rng.next(),
    }) & mask
}

fn tweak_leaf(chunk: &mut Chunk, leaf: &Leaf, cut: u64, rng: &mut Rng, log: &mut String) {
    let len = leaf.at.len();
    if len == 0 {
        return;
    }
    let old = chunk.0[leaf.at.clone()].to_vec();
    if len == 1 && leaf.wire == WIRE_BOOL {
        chunk.0[leaf.at.start] ^= 1;
    } else if matches!(len, 1 | 2 | 4 | 8) && leaf.wire != WIRE_ARRAY {
        let new = tweak(read_int(&old), len, cut, rng);
        write_int(&mut chunk.0[leaf.at.clone()], new);
    } else {
        // An opaque array: one aligned window of it.
        let width = (*rng.pick(&[1_usize, 1, 2, 4, 8])).min(len);
        let at = leaf.at.start + width * rng.index(len / width);
        let window = at..at + width;
        let new = tweak(read_int(&chunk.0[window.clone()]), width, cut, rng);
        write_int(&mut chunk.0[window], new);
    }
    let _ = write!(
        log,
        " tweak {}{} {old:02x?}->{:02x?};",
        chunk.name(),
        leaf.path,
        &chunk.0[leaf.at.clone()]
    );
}

/// The File encoding has fixed lengths, so a leaf of another cut of the
/// same machine sits at the same offsets.
#[allow(clippy::too_many_lines)] // One dispatch over the kinds of change.
fn mutate(base: &Base, donor: &Base, rng: &mut Rng, log: &mut String) -> Image {
    let mut image = base.image.clone();
    let rounds = if rng.below(8) == 0 { 2 } else { 1 };
    for _ in 0..rounds {
        let kind = rng.below(100);
        let c = scalar_chunk(base, rng);
        let from = donor
            .image
            .chunks
            .iter()
            .find(|d| d.key() == base.image.chunks[c].key());
        let leaves = &base.leaves[c];
        match (kind, from) {
            // One or a few fields from another instant.
            (0..26, Some(from)) => {
                let differing: Vec<&Leaf> = leaves
                    .iter()
                    .filter(|l| image.chunks[c].0[l.at.clone()] != from.0[l.at.clone()])
                    .collect();
                if differing.is_empty() {
                    continue;
                }
                for _ in 0..if rng.below(4) == 0 {
                    1 + rng.below(4)
                } else {
                    1
                } {
                    let leaf = *rng.pick(&differing);
                    let _ = write!(
                        log,
                        " donor {}{} {:02x?}->{:02x?};",
                        image.chunks[c].name(),
                        leaf.path,
                        &image.chunks[c].0[leaf.at.clone()],
                        &from.0[leaf.at.clone()]
                    );
                    image.chunks[c].0[leaf.at.clone()].copy_from_slice(&from.0[leaf.at.clone()]);
                }
            }
            // Every field under one path prefix.
            (26..34, Some(from)) => {
                let depth = 2 + rng.index(3);
                let prefix: Vec<&str> = rng.pick(leaves).path.split('.').take(depth).collect();
                let prefix = prefix.join(".");
                for leaf in leaves.iter().filter(|l| l.path.starts_with(&prefix)) {
                    image.chunks[c].0[leaf.at.clone()].copy_from_slice(&from.0[leaf.at.clone()]);
                }
                let _ = write!(log, " subtree {}{prefix};", image.chunks[c].name());
            }
            // A whole chunk from another instant, often this one.
            (34..42, _) => {
                let c = if rng.below(4) == 0 {
                    1 + rng.index(image.chunks.len() - 2)
                } else {
                    c
                };
                let key = base.image.chunks[c].key();
                if let Some(from) = donor.image.chunks.iter().find(|d| d.key() == key) {
                    let _ = write!(log, " chunk {};", from.name());
                    image.chunks[c] = from.clone();
                }
            }
            (42..74, _) => {
                let leaf = rng.pick(leaves).clone();
                tweak_leaf(&mut image.chunks[c], &leaf, base.cut, rng, log);
            }
            // The same shift on every time in one chunk.
            (74..80, _) => {
                let delta = *rng.pick(&[1_u64, 7, 15, 105, 14, 30, 210, 2688]);
                let delta = if rng.below(2) == 0 {
                    delta
                } else {
                    delta.wrapping_neg()
                };
                let chunk = &mut image.chunks[c];
                let mut n = 0;
                for leaf in leaves
                    .iter()
                    .filter(|l| l.at.len() == 8 && l.wire == WIRE_TIME)
                {
                    let value = read_int(&chunk.0[leaf.at.clone()]);
                    if value != u64::MAX && value.abs_diff(base.cut) < 1 << 24 {
                        write_int(&mut chunk.0[leaf.at.clone()], value.wrapping_add(delta));
                        n += 1;
                    }
                }
                let _ = write!(log, " shift {} {n} times;", chunk.name());
            }
            (80..84, _) => {
                let identity = &mut image.chunks[0].0;
                let end = identity.len() - SUM;
                let old = read_int(&identity[end - 8..end]);
                let new = tweak(old, 8, base.cut, rng);
                write_int(&mut identity[end - 8..end], new);
                let _ = write!(log, " cut {old}->{new};");
            }
            // A byte anywhere in a scalar chunk, its header included.
            (84..94, _) => {
                let chunk = &mut image.chunks[c];
                let at = rng.index(chunk.0.len() - SUM);
                let old = chunk.0[at];
                chunk.0[at] = match rng.below(4) {
                    0 => old ^ (1 << rng.below(8)),
                    1 => old.wrapping_add(1),
                    2 => old.wrapping_sub(1),
                    _ => rng.next().to_le_bytes()[0],
                };
                let _ = write!(log, " byte {}@{at};", chunk.name());
            }
            // A bit anywhere in the file, the header included.
            (94.., _) => {
                let c = rng.index(image.chunks.len() + 1);
                let bit = 1 << rng.below(8);
                if c == image.chunks.len() {
                    let at = rng.index(FILE_HEADER);
                    image.header[at] ^= bit;
                    let _ = write!(log, " header@{at};");
                } else {
                    let chunk = &mut image.chunks[c];
                    let at = rng.index(chunk.0.len() - SUM);
                    chunk.0[at] ^= bit;
                    let _ = write!(log, " bit {}@{at};", chunk.name());
                }
            }
            _ => {}
        }
    }
    for chunk in &mut image.chunks {
        chunk.repair();
    }
    image
}

// ------------------------------------------------------------------ runner

std::thread_local! {
    static CAPTURE: Cell<bool> = const { Cell::new(false) };
    static MESSAGE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Panics on a thread that is running a perturbed image are recorded
/// instead of printed. Every other panic keeps the default report.
fn capture_panics() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(alloc::boxed::Box::new(move |info| {
            if CAPTURE.get() {
                MESSAGE.set(format!("{info}").replace('\n', " "));
            } else {
                previous(info);
            }
        }));
    });
}

/// The wall-clock limit on one image's runs. A run that does not return
/// cannot be stopped, so the watchdog reports it and ends the process.
struct Watchdog {
    clock: std::time::Instant,
    started: AtomicU64,
    finding: Mutex<(String, Vec<u8>)>,
}

const IDLE: u64 = u64::MAX;

impl Watchdog {
    fn spawn(limit_ms: u64, out: Option<PathBuf>) -> Arc<Self> {
        let watchdog = Arc::new(Self {
            clock: std::time::Instant::now(),
            started: AtomicU64::new(IDLE),
            finding: Mutex::new((String::new(), Vec::new())),
        });
        let watch = Arc::downgrade(&watchdog);
        thread::spawn(move || {
            while let Some(watchdog) = watch.upgrade() {
                let started = watchdog.started.load(Ordering::SeqCst);
                if started != IDLE && watchdog.elapsed().saturating_sub(started) > limit_ms {
                    let finding = watchdog.finding.lock().unwrap();
                    eprintln!("HANG: no return within {limit_ms} ms: {}", finding.0);
                    if let Some(dir) = &out {
                        fs::write(dir.join("hang.tops"), &finding.1).unwrap();
                    }
                    std::process::exit(86);
                }
                drop(watchdog);
                thread::sleep(Duration::from_millis(100));
            }
        });
        watchdog
    }

    fn elapsed(&self) -> u64 {
        u64::try_from(self.clock.elapsed().as_millis()).unwrap_or(u64::MAX - 1)
    }

    fn begin(&self, description: &str, bytes: &[u8]) {
        let mut finding = self.finding.lock().unwrap();
        finding.0.clear();
        finding.0.push_str(description);
        finding.1.clear();
        finding.1.extend_from_slice(bytes);
        drop(finding);
        self.started.store(self.elapsed(), Ordering::SeqCst);
    }

    fn end(&self) {
        self.started.store(IDLE, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Tally {
    images: u64,
    unchanged: u64,
    refused: u64,
    loaded: u64,
    clean: u64,
    stopped: u64,
    findings: Vec<String>,
}

/// What a run of one loaded image ended in, for both modes.
enum Verdict {
    Clean,
    /// Both modes stopped at one cut on a device refusal, in one state.
    /// Strict video stops on register values it has no timing for, which
    /// a program can write as well as a file can hold.
    Stopped,
    Panicked(String),
    Outcome(
        RunOutcome<core::convert::Infallible>,
        RunOutcome<core::convert::Infallible>,
    ),
    Diverged(u64, u64),
}

fn run_both(
    machines: &mut (System<Md>, System<Md>),
    tools: &mut super::MdFileTools,
    bytes: &[u8],
    end: Time,
) -> Verdict {
    let (play, exact) = machines;
    CAPTURE.set(true);
    let ran = panic::catch_unwind(panic::AssertUnwindSafe(|| {
        let a = play.run_until(&mut Play, end, &mut play.slot());
        exact.load_file(bytes, tools).unwrap();
        let b = exact.run_until(
            &mut Inspect::trace(Silent, TableKind::Exact),
            end,
            &mut exact.slot(),
        );
        (a, b, hash(play), hash(exact))
    }));
    CAPTURE.set(false);
    match ran {
        Err(_) => Verdict::Panicked(MESSAGE.take()),
        Ok((a @ RunOutcome::DeviceStopped { .. }, b, ha, hb)) if a == b && ha == hb => {
            Verdict::Stopped
        }
        Ok((a, b, _, _)) if a != RunOutcome::Reached(end) || b != RunOutcome::Reached(end) => {
            Verdict::Outcome(a, b)
        }
        Ok((_, _, a, b)) if a != b => Verdict::Diverged(a, b),
        Ok(_) => Verdict::Clean,
    }
}

/// Perturb, load, and run everything that loads under Play and Exact.
#[test]
#[allow(clippy::too_many_lines)] // One loop: perturb, load, run, classify.
fn perturbed_files_load_or_refuse_cleanly() {
    let seed = setting("TOP_FILE_ROBUSTNESS_SEED", 1);
    let from = setting("TOP_FILE_ROBUSTNESS_FROM", 0);
    let iters = setting("TOP_FILE_ROBUSTNESS_ITERS", 1_000);
    let out = env::var_os("TOP_FILE_ROBUSTNESS_OUT").map(PathBuf::from);
    if let Some(dir) = &out {
        fs::create_dir_all(dir).unwrap();
    }
    let watchdog = Watchdog::spawn(
        setting("TOP_FILE_ROBUSTNESS_TIMEOUT_MS", 60_000),
        out.clone(),
    );
    capture_panics();
    let rare_steps = setting("TOP_FILE_ROBUSTNESS_RARE", 1_500);
    let longest = setting("TOP_FILE_ROBUSTNESS_SPAN", 20_000);
    let set = workloads();
    let corpora: Vec<Vec<Base>> = set.iter().map(|w| corpus(w, seed, rare_steps)).collect();
    let mut machines: Vec<_> = set.iter().map(|w| (open(w, 3), open(w, 4))).collect();
    let mut tools: Vec<_> = machines
        .iter()
        .map(|m| m.0.file_tools(0).unwrap())
        .collect();
    let mut tally = Tally::default();
    for iter in from..from + iters {
        let mut rng = Rng(xxh64(seed, &iter.to_be_bytes()));
        let w = rng.index(set.len());
        let bases = &corpora[w];
        let mut b = rng.index(bases.len());
        if rng.below(4) == 0 {
            let rare: Vec<usize> = (0..bases.len()).filter(|&i| bases[i].rare).collect();
            if !rare.is_empty() {
                b = *rng.pick(&rare);
            }
        }
        let d = (b + 1 + rng.index(bases.len() - 1)) % bases.len();
        let mut log = format!(
            "seed {seed} iter {iter} {} cut {} donor {}:",
            set[w].name, bases[b].cut, bases[d].cut
        );
        let bytes = mutate(&bases[b], &bases[d], &mut rng, &mut log).bytes();
        tally.images += 1;
        if bytes == bases[b].image.bytes() {
            tally.unchanged += 1;
            continue;
        }
        let span = match rng.below(100) {
            0..80 => 2_000 + rng.below(18_000),
            80..96 => 100_000 + rng.below(200_000),
            _ => 1_000_000 + rng.below(1_000_000),
        }
        .min(longest);
        let finding = |class: &str, detail: String, tally: &mut Tally| {
            let line = format!("{class}: {log} {detail}");
            if let Some(dir) = &out {
                fs::write(dir.join(format!("{class}-{seed}-{iter}.tops")), &bytes).unwrap();
            }
            eprintln!("{line}");
            tally.findings.push(line);
        };
        let play = &mut machines[w].0;
        let before = (play.cut(), hash(play));
        if play.load_file(&bytes, &mut tools[w]).is_err() {
            tally.refused += 1;
            if (play.cut(), hash(play)) != before {
                finding(
                    "moved",
                    String::from("a refusal changed the machine"),
                    &mut tally,
                );
            }
            continue;
        }
        tally.loaded += 1;
        let Some(end) = play
            .cut()
            .edge
            .checked_add(span)
            .filter(|end| *end < 1 << 62)
        else {
            continue;
        };
        watchdog.begin(&log, &bytes);
        let verdict = run_both(&mut machines[w], &mut tools[w], &bytes, Time::md(end));
        watchdog.end();
        match verdict {
            Verdict::Clean => tally.clean += 1,
            Verdict::Stopped => tally.stopped += 1,
            Verdict::Panicked(message) => {
                let class = if message.contains("assertion") {
                    "assertion"
                } else {
                    "panic"
                };
                finding(class, message, &mut tally);
                machines[w] = (open(&set[w], 3), open(&set[w], 4));
            }
            Verdict::Outcome(a, b) => {
                finding("outcome", format!("play {a:?} exact {b:?}"), &mut tally);
            }
            Verdict::Diverged(a, b) => {
                finding(
                    "diverged",
                    format!("span {span} play {a:016x} exact {b:016x}"),
                    &mut tally,
                );
            }
        }
    }
    println!(
        "file robustness: seed {seed}, {} images over {} workloads: {} unchanged, {} refused, {} loaded, {} ran clean, {} stopped alike, {} findings",
        tally.images,
        set.len(),
        tally.unchanged,
        tally.refused,
        tally.loaded,
        tally.clean,
        tally.stopped,
        tally.findings.len()
    );
    assert!(tally.findings.is_empty(), "{:#?}", tally.findings);
}

/// Every edge across `windows` Z80 INT windows after `edge`: the line
/// stands from H=1 of the first blank line to the next V step, and the
/// reader refuses it standing anywhere else. The first window is swept from
/// where a coarse search finds it through its fall, the next ones from
/// before their rise. A frame costs seconds unoptimised, so CI sweeps one
/// window of three programs: H40, PAL, and a Z80 taking INT.
fn int_windows(
    md: &mut System<Md>,
    w: &Workload,
    mut edge: u64,
    windows: u64,
    check: &mut dyn FnMut(&System<Md>),
) {
    let int = |md: &System<Md>| md.machine.sys.seed().timing.z80_int() != 0;
    let frame = if w.board.pal { 313 } else { 262 } * 3_420 * 3;
    let mut rise = None;
    for _ in 0..windows {
        match rise {
            None => {
                while !int(md) {
                    edge += 1_000;
                    run(md, edge);
                }
                rise = Some(edge);
            }
            Some(at) => {
                edge = edge.max(at + frame - 1_500);
                run(md, edge);
            }
        }
        let from = edge;
        let (mut high, mut after) = (int(md), 0);
        while after < 500 {
            edge += 1;
            run(md, edge);
            check(md);
            if !high && int(md) {
                rise = Some(edge);
            }
            high |= int(md);
            after += u64::from(high && !int(md));
            assert!(edge < from + 2 * frame, "{}: no Z80 INT window", w.name);
        }
    }
}

/// Every cut a run reaches is a valid image, so the reader accepts it:
/// every edge from power-on, sparse edges after the start, every edge
/// across host reset pulses of several lengths, and every edge across Z80
/// INT windows (`int_windows`). Every 61st cut also goes through a File
/// into a second machine.
#[test]
fn valid_cuts_are_accepted() {
    let per = 100 * setting("TOP_FILE_ROBUSTNESS_SWEEP", 2);
    let mut total = 0;
    for w in workloads() {
        let mut md = open(&w, 1);
        let mut dest = open(&w, 2);
        let mut tools = dest.file_tools(0).unwrap();
        let mut buffer = vec![0; tools.size_bound()];
        let mut rng = Rng(xxh64(7, w.name.as_bytes()));
        md.submit_input(Time::md(w.start + 150_000), PortId::One, InputEvent::Pad(3))
            .unwrap();
        let mut cuts = 0_u64;
        let mut check = |md: &System<Md>, cuts: &mut u64| {
            let machine = &md.machine.sys;
            let cut = md.cut();
            assert_eq!(
                MdMachine::validate_image(&machine.seed(), machine.config(), cut),
                Ok(()),
                "{} at {}",
                w.name,
                cut.edge
            );
            if *cuts % 61 == 0 {
                let n = md.save_file(&mut buffer, &mut tools).unwrap();
                assert!(dest.load_file(&buffer[..n], &mut tools).is_ok());
            }
            *cuts += 1;
        };
        check(&md, &mut cuts);
        let mut edge = 0_u64;
        let mut step =
            |md: &mut System<Md>, edge: &mut u64, count: u64, gap: u64, cuts: &mut u64| {
                for _ in 0..count {
                    *edge += 1 + rng.below(gap);
                    run(md, *edge);
                    check(md, cuts);
                }
            };
        step(&mut md, &mut edge, per, 1, &mut cuts);
        step(&mut md, &mut edge, per / 2, 97, &mut cuts);
        if w.start > edge {
            edge = w.start;
            run(&mut md, edge);
        }
        step(&mut md, &mut edge, per, 1, &mut cuts);
        step(&mut md, &mut edge, per / 2, 997, &mut cuts);
        for length in [3, 40, 700, 5_000, 40_000, 200] {
            let assert_at = edge + per / 2 + 300 + xxh64(length, w.name.as_bytes()) % 4_000;
            md.submit_reset(Time::md(assert_at), true).unwrap();
            md.submit_reset(Time::md(assert_at + length), false)
                .unwrap();
            edge = assert_at - per / 2;
            run(&mut md, edge);
            step(
                &mut md,
                &mut edge,
                per / 2 + length.min(per) + per,
                1,
                &mut cuts,
            );
            if assert_at + length > edge {
                let to = (assert_at + length - per / 2).max(edge);
                if to > edge {
                    edge = to;
                    run(&mut md, edge);
                }
                step(&mut md, &mut edge, per, 1, &mut cuts);
            }
        }
        let windows = if per >= 2_000 {
            per / 2_000
        } else {
            u64::from(matches!(w.name, "video" | "inline-pal" | "x-z80int"))
        };
        int_windows(&mut md, &w, edge, windows, &mut |md| check(md, &mut cuts));
        total += cuts;
    }
    println!("valid cuts: {total} accepted");
}

/// Play and Exact save the same image at every cut of a valid run: from
/// cuts after the start, some of them before a host reset pulse, to cuts
/// a few thousand edges on. A perturbed image that loads must meet the same
/// bar, so the test above relies on this one.
#[test]
fn play_and_exact_save_one_image() {
    let bases = setting("TOP_FILE_ROBUSTNESS_PAIRS", 3);
    let mut pairs = 0;
    for w in workloads() {
        let mut md = open(&w, 1);
        let mut tools = md.file_tools(0).unwrap();
        let mut buffer = vec![0; tools.size_bound()];
        let mut other = vec![0; tools.size_bound()];
        let mut rng = Rng(xxh64(11, w.name.as_bytes()));
        let (mut play, mut exact) = (open(&w, 3), open(&w, 4));
        let mut edge = w.start;
        run(&mut md, edge);
        for base in 0..bases {
            edge += 1 + rng.below(60_000);
            if base % 3 == 1 {
                let at = edge + 100 + rng.below(2_000);
                let length = *rng.pick(&[20, 40, 300, 900, 5_000]);
                md.submit_reset(Time::md(at), true).unwrap();
                md.submit_reset(Time::md(at + length), false).unwrap();
            }
            run(&mut md, edge);
            let n = md.save_file(&mut buffer, &mut tools).unwrap();
            let image = buffer[..n].to_vec();
            for _ in 0..5 {
                let end = Time::md(edge + 1 + rng.below(8_000));
                play.load_file(&image, &mut tools).unwrap();
                exact.load_file(&image, &mut tools).unwrap();
                assert_eq!(
                    play.run_until(&mut Play, end, &mut play.slot()),
                    RunOutcome::Reached(end)
                );
                let exact_run = exact.run_until(
                    &mut Inspect::trace(Silent, TableKind::Exact),
                    end,
                    &mut exact.slot(),
                );
                assert_eq!(exact_run, RunOutcome::Reached(end));
                let a = play.save_file(&mut buffer, &mut tools).unwrap();
                let b = exact.save_file(&mut other, &mut tools).unwrap();
                assert!(
                    buffer[..a] == other[..b],
                    "{} from {edge} to {}",
                    w.name,
                    end.edge
                );
                pairs += 1;
            }
        }
    }
    println!("Play and Exact: {pairs} cut pairs saved one image");
}
