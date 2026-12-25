// SPDX-License-Identifier: MPL-2.0
//! What a state of many megabytes costs today: the table of ADR-0071 §10.
//!
//! ```text
//! large_state cost     instructions and clock time, B1 to B5
//! large_state memory   committed host memory, B6 (Linux and macOS)
//! large_state codec    codecs on differences of synthetic pictures, B7
//! ```
//!
//! Each row is the smallest of five runs. Instructions are user-space ones of
//! this thread, on Linux only, and do not depend on the load of the host.
//! Clock time does.

use std::{env, hint::black_box, num::NonZeroU64, process::Command, time::Instant};

use top_state::{
    ChunkId, Cursor, DeltaSink, Form, HashCache, MachineIdentity, MemBlock, MemClass, MemId, PAGE,
    Pod, Scratch, Slot, StateError, Stateful, Synced, delta, encode,
    file::{self, Directory, FileMachine, Identity, MediaPolicy, PowerOn, Schema, Visitor},
    hash, save, size_bound,
};

const MIB: usize = 1 << 20;
const RUNS: usize = 5;

/// The layout `TEST` version 1 of `schemas/`.
#[derive(Clone, Copy, Pod)]
struct Scalars {
    #[id(1)]
    value: u16,
    #[id(2)]
    flag: bool,
}

const SCHEMA: Schema<Scalars> = Schema {
    tag: *b"TEST",
    version: 1,
    previous: None,
};
const SCALARS: Scalars = Scalars {
    value: 1,
    flag: true,
};

struct Machine {
    scalars: Scalars,
    ram: MemBlock,
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = ();
    const CHUNK: ChunkId = SCHEMA.tag;
    const VERSION: u16 = SCHEMA.version;
    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars;
    }
    fn load_scalars(&mut self, src: &Scalars) {
        self.scalars = *src;
    }
    fn validate(_: &Scalars, (): &()) -> Result<(), StateError> {
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.ram);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.ram);
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, v: &mut V) -> Result<(), file::Error> {
        v.instance([0; 4], &SCHEMA, s)
    }
}

/// A machine with one block, whose first `used` bytes are not zero.
fn machine(len: usize, used: usize) -> Synced<Machine> {
    let id = MemId {
        path: [0; 4],
        key: 1,
    };
    let mut ram = MemBlock::new(id, MemClass::Volatile, len);
    let mut noise = Noise(0x1234_5678_9abc_def1);
    assert!(ram.update(0, used, |bytes| noise.fill(bytes)));
    Synced::new(
        Machine {
            scalars: SCALARS,
            ram,
        },
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint: [7; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .expect("a valid layout")
}

fn identity() -> Identity<'static> {
    Identity {
        major: 1,
        release: 1,
        power: PowerOn::default(),
        fields: &[],
        manifest: &[],
    }
}

fn file_buffer(m: &Synced<Machine>) -> Vec<u8> {
    let mut scratch = Scratch::new(SCALARS);
    let (len, _) = file::buffer_requirements(m, &identity(), &mut scratch).expect("it fits");
    vec![0; len]
}

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn fill(&mut self, bytes: &mut [u8]) {
        for chunk in bytes.chunks_mut(8) {
            // Never a zero byte, so that no page is zero.
            let word = (self.next() | 0x0101_0101_0101_0101).to_le_bytes();
            chunk.copy_from_slice(&word[..chunk.len()]);
        }
    }
}

#[cfg(target_os = "linux")]
fn count(op: impl FnOnce()) -> Option<u64> {
    let mut counter = perf_event::Builder::new().observe_self().build().ok()?;
    counter.enable().ok()?;
    op();
    counter.disable().ok()?;
    let read = counter.read_count_and_time().ok()?;
    (read.time_running > 0 && read.time_running == read.time_enabled).then_some(read.count)
}

#[cfg(not(target_os = "linux"))]
fn count(op: impl FnOnce()) -> Option<u64> {
    op();
    None
}

/// Prints the smallest of five runs. `prepare` is not measured.
fn row<S, T>(
    size: usize,
    name: &str,
    state: &mut S,
    mut prepare: impl FnMut(&mut S) -> T,
    mut op: impl FnMut(&mut S, T) -> T,
) {
    let mut best_time = f64::INFINITY;
    let mut best_count = None::<u64>;
    for _ in 0..RUNS {
        let input = prepare(state);
        let mut output = None;
        let start = Instant::now();
        let counted = count(|| output = Some(op(state, input)));
        best_time = best_time.min(start.elapsed().as_secs_f64() * 1e3);
        black_box(&output);
        best_count = match (best_count, counted) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
    let instructions = best_count.map_or_else(|| "-".into(), |n| n.to_string());
    println!(
        "| {} | {name} | {instructions} | {best_time:.3} |",
        size / MIB
    );
}

/// The capture of ADR-0071 H3, on the present `delta`: compare with the
/// mirror, keep the difference, copy.
struct Capture {
    mirror: Vec<u8>,
    record: Vec<u8>,
    used: usize,
}

impl DeltaSink<Machine> for Capture {
    fn scalars(&mut self, _: &Scalars) {}
    fn page(&mut self, _: MemId, _: MemClass, page: usize, bytes: &[u8]) {
        let old = &mut self.mirror[page * PAGE..][..bytes.len()];
        if old == bytes {
            return;
        }
        let out = &mut self.record[self.used..][..bytes.len()];
        for ((out, old), new) in out.iter_mut().zip(old.iter()).zip(bytes) {
            *out = old ^ new;
        }
        old.copy_from_slice(bytes);
        self.used += bytes.len();
    }
}

/// Stamps `pages` pages, next to each other or spread over the block. With
/// `change`, 32 bytes of each page get a new value.
fn touch(m: &mut Synced<Machine>, pages: usize, spread: bool, change: bool) {
    let total = m.sys.ram.len() / PAGE;
    let step = if spread { total / pages } else { 1 };
    for page in 0..pages {
        let done = m.sys.ram.update(page * step * PAGE, PAGE, |bytes| {
            if change {
                for byte in bytes.iter_mut().step_by(128) {
                    *byte ^= 0x55;
                }
            }
        });
        assert!(done);
    }
}

fn cost() {
    println!("| MiB | case | instructions | ms |\n| ---: | --- | ---: | ---: |");
    for size in [8, 16, 32, 160].map(|mib| mib * MIB) {
        copies(size);
        captures(size);
        files(size, size, "full");
        if size == 160 * MIB {
            files(size, 4 * MIB, "4 MiB used");
        }
    }
}

fn copies(size: usize) {
    let mut m = machine(size, size);
    let mut image = vec![1; size_bound(&m)];
    row(
        size,
        "B1 first save into a slot",
        &mut m,
        |m| Slot::new(m, SCALARS),
        |m, mut slot| {
            save(m, &mut slot).expect("save");
            slot
        },
    );
    row(
        size,
        "B1 positional image",
        &mut m,
        |_| (),
        |m, ()| {
            let mut scratch = Scratch::new(SCALARS);
            encode(m, Form::Positional, &mut image, &mut scratch).expect("encode");
        },
    );
}

fn captures(size: usize) {
    let mut m = machine(size, size);
    let mut slot = Slot::new(&m, SCALARS);
    save(&mut m, &mut slot).expect("save");
    row(
        size,
        "B4 save, no page stamped",
        &mut (&mut m, &mut slot),
        |_| (),
        |(m, slot), ()| save(m, slot).expect("save"),
    );
    let mirror = m.sys.ram.bytes().to_vec();
    let mut history = Capture {
        mirror,
        record: vec![1; size],
        used: 0,
    };
    let mut cursor = Cursor::default();
    let mut capture = |m: &mut Synced<Machine>, history: &mut Capture| {
        history.used = 0;
        let pending = delta(m, &cursor, history, &mut Scratch::new(SCALARS));
        top_state::ack(&mut cursor, pending);
    };
    capture(&mut m, &mut history);
    for (pages, spread) in [(150, false), (1000, true), (3000, true)] {
        if pages > size / PAGE {
            continue;
        }
        let name = format!("B2 save, {pages} pages");
        row(
            size,
            &name,
            &mut (&mut m, &mut slot),
            |(m, _)| touch(m, pages, spread, true),
            |(m, slot), ()| save(m, slot).expect("save"),
        );
        capture(&mut m, &mut history);
        for (what, change) in [("B2 capture", true), ("B3 capture, equal", false)] {
            let name = format!("{what}, {pages} pages");
            row(
                size,
                &name,
                &mut (&mut m, &mut history),
                |(m, _)| touch(m, pages, spread, change),
                |(m, history), ()| capture(m, history),
            );
            assert_eq!(history.used, if change { pages * PAGE } else { 0 });
        }
        save(&mut m, &mut slot).expect("save");
    }
}

fn files(size: usize, used: usize, what: &str) {
    let mut m = machine(size, used);
    let mut out = file_buffer(&m);
    out.fill(1);
    let mut len = 0;
    row(
        size,
        &format!("B5 file save, {what}"),
        &mut m,
        |_| (),
        |m, ()| {
            let mut scratch = Scratch::new(SCALARS);
            len = file::encode(m, &identity(), &mut out, &mut scratch).expect("encode");
        },
    );
    let mut other = machine(size, 0);
    row(
        size,
        &format!("B5 file load, {what}, {} KiB", len / 1024),
        &mut other,
        |_| (),
        |m, ()| load_file(m, &out[..len]),
    );
    let mut scratch = Scratch::new(SCALARS);
    row(
        size,
        &format!("B5 first hash, {what}"),
        &mut m,
        |m| HashCache::new(m, &mut Scratch::new(SCALARS)),
        |m, mut cache| {
            hash(m, &mut cache, &mut scratch).expect("hash");
            cache
        },
    );
    let mut cache = HashCache::new(&m, &mut scratch);
    hash(&mut m, &mut cache, &mut scratch).expect("hash");
    row(
        size,
        &format!("B5 next hash, 150 pages, {what}"),
        &mut m,
        |m| touch(m, 150, false, true),
        |m, ()| {
            hash(m, &mut cache, &mut scratch).expect("hash");
        },
    );
}

fn load_file(m: &mut Synced<Machine>, image: &[u8]) {
    file::decode(
        m,
        &identity(),
        image,
        &mut Scratch::new(SCALARS),
        &mut Directory::new(16),
        MediaPolicy::Require,
    )
    .expect("decode");
}

/// Resident memory of this process in KiB, from `ps`.
fn resident() -> u64 {
    let pid = std::process::id().to_string();
    let output = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("a number from ps")
}

fn memory() {
    let size = 160 * MIB;
    let start = resident();
    println!("| step, with an empty block of 160 MiB | resident MiB above the start |");
    println!("| --- | ---: |");
    let report = |name: &str| {
        println!("| {name} | {} |", resident().saturating_sub(start) / 1024);
    };
    let mut m = machine(size, 0);
    report("block built");
    let mut slot = Slot::new(&m, SCALARS);
    report("slot built");
    let mut out = file_buffer(&m);
    report("file buffer built");
    let len = file::encode(&m, &identity(), &mut out, &mut Scratch::new(SCALARS)).expect("encode");
    report("file saved");
    save(&mut m, &mut slot).expect("save");
    report("slot saved");
    let mut other = machine(size, 0);
    report("second machine built");
    load_file(&mut other, &out[..len]);
    report("file loaded into it");
    black_box((&m, &slot, &other));
}

const WIDTH: usize = 320;
const HEIGHT: usize = 240;

/// A picture of 16-bit pixels: a gradient, tiles and a noisy band.
fn picture(shift: usize, fade: u16) -> Vec<u8> {
    let mut noise = Noise(0x5eed);
    let texture: Vec<u16> = (0..64 * 64)
        .map(|_| noise.next().to_le_bytes()[0].into())
        .collect();
    let mut bytes = Vec::with_capacity(WIDTH * HEIGHT * 2);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let at = x + shift;
            let level = match y / 80 {
                0 => u16::try_from(y / 4).expect("a small number"),
                1 => u16::from((at / 16 + y / 16) % 2 == 0) * 24,
                _ => texture[y % 64 * 64 + at % 64] % 32,
            };
            let level = level * fade / 32;
            bytes.extend((level << 11 | level << 6 | level).to_be_bytes());
        }
    }
    bytes
}

/// The run-length codec that `top-session` had before `lz4_flex`, without its limit.
fn run_length(raw: &[u8]) -> Vec<u8> {
    let repeat = |at: usize| {
        let tail = &raw[at..raw.len().min(at + 128)];
        tail.iter().take_while(|&&b| b == raw[at]).count()
    };
    let header = |count: usize| u8::try_from(count - 1).expect("at most 128");
    let mut packed = Vec::new();
    let mut at = 0;
    while at < raw.len() {
        let run = repeat(at);
        if run >= 4 {
            packed.extend([header(run) | 0x80, raw[at]]);
            at += run;
        } else {
            let start = at;
            at += 1;
            while at < raw.len() && at - start < 128 && repeat(at) < 4 {
                at += 1;
            }
            packed.push(header(at - start));
            packed.extend_from_slice(&raw[start..at]);
        }
    }
    packed
}

type Codec = fn(&[u8]) -> Vec<u8>;

fn codec() {
    let xor = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| a ^ b).collect::<Vec<_>>();
    let base = picture(0, 32);
    let mut noise = vec![0; base.len()];
    Noise(77).fill(&mut noise);
    let cases = [
        ("still picture, whole", base.clone()),
        ("scroll by 1 pixel", xor(&base, &picture(1, 32))),
        ("scroll by 16 pixels", xor(&base, &picture(16, 32))),
        ("fade by one step", xor(&base, &picture(0, 31))),
        ("noise", noise),
    ];
    let codecs: [(&str, Codec); 2] = [
        ("run-length", run_length),
        ("lz4_flex", lz4_flex::block::compress),
    ];
    println!(
        "| difference | codec | bytes of {} | instructions |",
        base.len()
    );
    println!("| --- | --- | ---: | ---: |");
    for (name, raw) in &cases {
        for (codec, pack) in codecs {
            let mut len = 0;
            // Page by page, as a record is made.
            let counted = count(|| len = raw.chunks(PAGE).map(|page| pack(page).len()).sum());
            let counted = counted.map_or_else(|| "-".into(), |n| n.to_string());
            println!("| {name} | {codec} | {len} | {counted} |");
        }
    }
}

fn main() {
    match env::args().nth(1).as_deref() {
        Some("cost") => cost(),
        Some("memory") => memory(),
        Some("codec") => codec(),
        _ => eprintln!("usage: large_state cost | memory | codec"),
    }
}
