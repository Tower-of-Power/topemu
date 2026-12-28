// SPDX-License-Identifier: MPL-2.0
use std::{env, fs, num::NonZeroU64, path::PathBuf, process::Command};

use top_core::{
    Board, Compatibility, Exec, FileError, InputEvent, Inspect, Md, MdAudioMix, MdBoardFilter,
    MdOptions, Observer, Play, PortId, RunOutcome, Silent, System, TableKind, Time,
    av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span},
};
use top_state::xxh64;
mod support;

fn workload(name: &str) -> (Board, Vec<u8>, u64) {
    let board = Board {
        pal: matches!(name, "game-pal" | "inline-pal"),
        ..Board::EARLY_NTSC
    };
    if matches!(name, "video" | "video-read") {
        return (board, video(name == "video-read"), 32_000);
    }
    if matches!(name, "idle" | "main" | "both" | "inline" | "inline-pal") {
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
        (board, rom, 32_000)
    } else {
        let dir = env::var_os("TOP_MD_TESTROM_DIR").expect("assemble the MD workloads");
        let rom = fs::read(PathBuf::from(dir).join(format!("{name}.bin"))).unwrap();
        (board, rom, 50_000_000)
    }
}

// The other in-memory programs leave the VDP at power-on, so the suite CI
// runs would not notice VDP state missing from an image. This one sets
// mode 5 with the display on, H40, both planes showing one tile, four
// colours and a vertical scroll. Its loop then either repeats a
// 68000-to-VRAM DMA or reads the data port back into work RAM, so a cut
// lands on DMA, FIFO and read-prefetch state.
fn video(read: bool) -> Vec<u8> {
    const CONTROL: u32 = 0x00c0_0004;
    const DATA: u32 = 0x00c0_0000;
    let mut rom = support::header();
    let port = |rom: &mut Vec<u8>, address, words: &[u16]| {
        for &word in words {
            support::write(rom, address, word, true);
        }
    };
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
    // 68000 to VRAM: ROM $100 onwards to VRAM $0400, `len` words.
    let dma = |len: u16| [0x9300 | len, 0x9400, 0x9580, 0x9600, 0x9700, 0x4400, 0x0080];
    if read {
        port(&mut rom, CONTROL, &dma(8));
        port(&mut rom, CONTROL, &[0x0400, 0x0000]);
    }
    let start = rom.len();
    if read {
        // MOVE.W $C00000,D0 / ADD.W D0,$FF0002
        support::emit(&mut rom, &[0x3039, 0x00c0, 0x0000, 0xd179, 0x00ff, 0x0002]);
    } else {
        port(&mut rom, CONTROL, &dma(0x60));
    }
    support::emit(&mut rom, &[0x5279, 0x00ff, 0x0000]);
    // BRA.W to `start`: the displacement counts from the extension word.
    let back = u16::try_from(rom.len() + 2 - start).unwrap();
    support::emit(&mut rom, &[0x6000, back.wrapping_neg()]);
    rom
}

fn hash(md: &mut System<Md>) -> u64 {
    let (mut scratch, mut cache) = md.hash_tools();
    md.state_hash(&mut scratch, &mut cache).unwrap()
}

#[derive(Default)]
struct Video(Vec<u8>);
impl FrameSink for Video {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        for (i, code) in codes.iter().enumerate() {
            self.0.extend_from_slice(&span.raster.to_be_bytes());
            self.0
                .extend_from_slice(&(span.start + i as u64 * span.period).to_be_bytes());
            self.0
                .extend_from_slice(&u16::try_from(span.period).unwrap().to_be_bytes());
            self.0.extend_from_slice(&code.0.to_be_bytes());
        }
    }
}

#[derive(Default)]
struct Audio(Vec<u8>);
impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        for (i, [l, r]) in batch.frames.iter().enumerate() {
            self.0
                .extend_from_slice(&(batch.first + i as u64).to_be_bytes());
            self.0.extend_from_slice(&l.to_be_bytes());
            self.0.extend_from_slice(&r.to_be_bytes());
        }
    }
}

#[derive(Default)]
struct Streams {
    video: Video,
    audio: Audio,
}

fn record<X: Exec>(md: &mut System<Md>, exec: &mut X, edge: u64, streams: &mut Streams)
where
    X::Obs: top_core::Rewind,
    <X::Obs as Observer>::Reason: std::fmt::Debug + PartialEq,
{
    let at = Time::md(edge);
    assert_eq!(
        md.run_with_sinks(
            exec,
            at,
            &mut md.slot(),
            &mut streams.video,
            &mut streams.audio
        ),
        RunOutcome::Reached(at)
    );
}

fn image(md: &System<Md>) -> Vec<u8> {
    let mut tools = md.file_tools(0).unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let used = md.save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(used);
    bytes
}

fn resume(md: &mut System<Md>, bytes: &[u8]) {
    let mut tools = md.file_tools(0).unwrap();
    let report = md.load_file(bytes, &mut tools).unwrap();
    assert_eq!(report.compatibility, Compatibility::Exact);
    assert!(!report.tainted);
}

fn compare_streams(expected: &Streams, actual: &Streams, name: &str, cut: u64) {
    for (stream, lhs, rhs) in [
        ("video", &expected.video.0, &actual.video.0),
        ("audio", &expected.audio.0, &actual.audio.0),
    ] {
        assert_eq!(lhs.len(), rhs.len(), "{name} {stream} length at cut {cut}");
        if let Some(i) = lhs.iter().zip(rhs).position(|(a, b)| a != b) {
            panic!(
                "{name} {stream} byte {i} at cut {cut}: expected {}, got {}",
                lhs[i], rhs[i]
            );
        }
    }
}

fn signature(md: &mut System<Md>, streams: &Streams) -> String {
    format!(
        "{:016x}/{:016x}/{:016x}",
        hash(md),
        xxh64(0, &streams.video.0),
        xxh64(0, &streams.audio.0)
    )
}

// This test entry also runs in a newly spawned copy of the test executable.
// The producer passes only the image path, workload, cuts and expected digests.
#[test]
#[ignore = "invoked by file_replay gate"]
fn replay_child() {
    let Ok(name) = env::var("TOP_REPLAY_NAME") else {
        return;
    };
    let (board, rom, start) = workload(&name);
    // This process reaches the producer's state from power-on by itself,
    // before it reads the image.
    let cut = Time::md(env::var("TOP_REPLAY_CUT").unwrap().parse().unwrap());
    let mut reset = boot(board, &rom, start, 2);
    assert_eq!(
        reset.run_until(&mut Play, cut, &mut reset.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(
        hash(&mut reset).to_string(),
        env::var("TOP_REPLAY_HASH").unwrap(),
        "{name} from power-on"
    );
    let mut md = support::machine(board, &rom, 1);
    resume(
        &mut md,
        &fs::read(env::var_os("TOP_REPLAY_IMAGE").unwrap()).unwrap(),
    );
    assert_eq!(
        md.cut().edge.to_string(),
        env::var("TOP_REPLAY_CUT").unwrap()
    );
    assert_eq!(
        hash(&mut md).to_string(),
        env::var("TOP_REPLAY_HASH").unwrap()
    );
    let mut streams = Streams::default();
    record(
        &mut md,
        &mut Play,
        env::var("TOP_REPLAY_END").unwrap().parse().unwrap(),
        &mut streams,
    );
    assert_eq!(
        signature(&mut md, &streams),
        env::var("TOP_REPLAY_RESULT").unwrap()
    );
    println!("replayed {name}");
}

// Power on, queue the pad event every run of a workload shares, and reach
// the first instant a cut may be taken at.
fn boot(board: Board, rom: &[u8], start: u64, id: u64) -> System<Md> {
    let mut md = support::machine(board, rom, id);
    md.submit_input(Time::md(start + 150_000), PortId::One, InputEvent::Pad(3))
        .unwrap();
    assert_eq!(
        md.run_until(&mut Play, Time::md(start), &mut md.slot()),
        RunOutcome::Reached(Time::md(start))
    );
    md
}

struct TempImage(PathBuf);
impl Drop for TempImage {
    fn drop(&mut self) {
        fs::remove_file(&self.0).unwrap();
    }
}

fn gate(name: &str) {
    let (board, rom, start) = workload(name);
    let end = start + 210_000;
    let boot = |id| boot(board, &rom, start, id);
    let mut oracle = boot(1);
    let mut whole = Streams::default();
    record(&mut oracle, &mut Play, end, &mut whole);
    let expected_hash = hash(&mut oracle);
    assert!(!whole.video.0.is_empty() && !whole.audio.0.is_empty());

    let mut exact = support::machine(board, &rom, 2);
    exact
        .submit_input(Time::md(start + 150_000), PortId::One, InputEvent::Pad(3))
        .unwrap();
    assert_eq!(
        exact.run_until(
            &mut Inspect::trace(Silent, TableKind::Exact),
            Time::md(end),
            &mut exact.slot()
        ),
        RunOutcome::Reached(Time::md(end))
    );
    assert_eq!(hash(&mut exact), expected_hash, "{name} Play/Exact");

    for seed in [0x546f_7765_724f_6650_u64, 0xfedc_ba98_7654_3210] {
        let offset = xxh64(seed, name.as_bytes()) % 120_000 + 1;
        let cut = start + offset;
        let mut source = boot(3);
        let mut prefix = Streams::default();
        record(&mut source, &mut Play, cut, &mut prefix);
        let cut_hash = hash(&mut source);
        let bytes = image(&source);
        let mut suffix = Streams::default();
        record(&mut source, &mut Play, end, &mut suffix);
        let result = signature(&mut source, &suffix);
        prefix.video.0.extend_from_slice(&suffix.video.0);
        prefix.audio.0.extend_from_slice(&suffix.audio.0);
        assert_eq!(
            hash(&mut source),
            expected_hash,
            "{name} repeated, cut {cut}"
        );
        compare_streams(&whole, &prefix, name, cut);

        let mut fresh = support::machine(board, &rom, 4);
        resume(&mut fresh, &bytes);
        assert_eq!(fresh.cut(), Time::md(cut));
        assert_eq!(hash(&mut fresh), cut_hash, "{name} import at {cut}");
        let mut replayed = Streams::default();
        record(&mut fresh, &mut Play, end, &mut replayed);
        assert_eq!(hash(&mut fresh), expected_hash, "{name} resumed at {cut}");
        compare_streams(&suffix, &replayed, name, cut);

        // A frontend loads into a machine that has been running: the
        // producer itself, which is now at `end`.
        resume(&mut source, &bytes);
        assert_eq!(source.cut(), Time::md(cut));
        assert_eq!(hash(&mut source), cut_hash, "{name} reload at {cut}");
        let mut again = Streams::default();
        record(&mut source, &mut Play, end, &mut again);
        assert_eq!(hash(&mut source), expected_hash, "{name} reloaded at {cut}");
        compare_streams(&suffix, &again, name, cut);

        let path = env::temp_dir().join(format!(
            "top-file-{}-{name}-{seed:x}.tops",
            std::process::id()
        ));
        fs::File::create_new(&path).unwrap();
        let temp = TempImage(path);
        fs::write(&temp.0, &bytes).unwrap();
        let runner = env::var_os("TOP_REPLAY_RUNNER")
            .map_or_else(|| env::current_exe().unwrap(), PathBuf::from);
        let child = Command::new(runner)
            .args(["--exact", "replay_child", "--ignored", "--nocapture"])
            .env("TOP_REPLAY_IMAGE", &temp.0)
            .env("TOP_REPLAY_NAME", name)
            .env("TOP_REPLAY_CUT", cut.to_string())
            .env("TOP_REPLAY_HASH", cut_hash.to_string())
            .env("TOP_REPLAY_END", end.to_string())
            .env("TOP_REPLAY_RESULT", result)
            .output()
            .unwrap();
        assert!(
            child.status.success()
                && String::from_utf8_lossy(&child.stdout).contains(&format!("replayed {name}")),
            "{name} child at {cut}\n{}\n{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
    }
}

#[test]
fn inline_file_replay() {
    for name in [
        "idle",
        "main",
        "both",
        "inline",
        "inline-pal",
        "video",
        "video-read",
    ] {
        gate(name);
    }
}

#[test]
#[ignore = "assemble with make full-machine ordinary game-workloads"]
fn assembled_file_replay() {
    for name in [
        "full-machine",
        "ordinary",
        "game",
        "dma",
        "game-h32",
        "game-pal",
    ] {
        gate(name);
    }
}

#[test]
fn file_refusal_preserves_live_machine() {
    let (board, rom, _) = workload("inline");
    let source = support::machine(board, &rom, 1);
    let bytes = image(&source);
    let mut different_rom = rom.clone();
    different_rom.push(0);
    for (board, cartridge, expected) in [
        (
            Board { pal: true, ..board },
            &rom,
            FileError::Identity("MD board"),
        ),
        (board, &different_rom, FileError::Manifest(0)),
    ] {
        let mut md = support::machine(board, cartridge, 2);
        let mut tools = md.file_tools(0).unwrap();
        assert_eq!(
            md.run_until(&mut Play, Time::md(400), &mut md.slot()),
            RunOutcome::Reached(Time::md(400))
        );
        let before = hash(&mut md);
        assert_eq!(md.load_file(&bytes, &mut tools), Err(expected));
        assert_eq!(md.cut(), Time::md(400));
        assert_eq!(hash(&mut md), before);
    }
}

// No replay workload moves the cartridge's own scalars away from power-on,
// so an image without them would pass the gate. Standard SSF: bank 0
// replaces the second CPU window, and the program keeps reading through it.
#[test]
fn cartridge_mapper_state_travels_in_the_image() {
    use top_core::cartridge::{Board as CartBoard, Format, Mapper};

    let mut rom = support::header();
    support::write(&mut rom, 0x00a1_30f3, 0, false);
    // MOVE.W $080000,$FF0000 / ADDQ.W #1,$FF0002 / BRA.S
    support::emit(
        &mut rom,
        &[
            0x33f9, 0x0008, 0x0000, 0x00ff, 0x0000, 0x5279, 0x00ff, 0x0002, 0x60ee,
        ],
    );
    rom.resize(0x10_0000, 0);
    rom[0x08_0000..0x08_0002].copy_from_slice(&[0x11, 0x11]);
    let banked = [rom[0], rom[1]];
    assert_ne!(banked, [0x11, 0x11]);
    let open = |id| {
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Raw,
            Box::new([]),
            &[],
            MdOptions {
                cartridge_board: Some(CartBoard {
                    mapper: Mapper::Ssf,
                    ..CartBoard::linear(161_079)
                }),
                ..MdOptions::default()
            },
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };
    let (cut, end) = (Time::md(20_001), Time::md(40_000));
    let mut source = open(1);
    assert_eq!(
        source.run_until(&mut Play, cut, &mut source.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(source.work_ram()[..2], banked);
    let bytes = image(&source);
    let mut fresh = open(2);
    resume(&mut fresh, &bytes);
    assert_eq!(hash(&mut fresh), hash(&mut source));
    for md in [&mut source, &mut fresh] {
        // The loop reads through the window again after the cut.
        assert_eq!(
            md.run_until(&mut Play, end, &mut md.slot()),
            RunOutcome::Reached(end)
        );
        assert_eq!(md.work_ram()[..2], banked);
    }
    assert_eq!(hash(&mut fresh), hash(&mut source));
}

// Alter only the requested IDEN value, preserving valid framing and checksum.
fn alter_identity(bytes: &mut [u8], change: impl FnOnce(&mut [u8])) {
    let chunk = &mut bytes[22..];
    assert_eq!(&chunk[..4], b"IDEN");
    let end = 23 + u32::from_be_bytes(chunk[19..23].try_into().unwrap()) as usize;
    change(&mut chunk[23..end]);
    let checksum = xxh64(0, &chunk[..end]);
    chunk[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
}

#[test]
fn composition_checks_named_compatibility_keys_before_commit() {
    let (board, rom, _) = workload("inline");
    let mut md = support::machine(board, &rom, 1);
    let mut tools = md.file_tools(0).unwrap();
    let original = image(&md);
    let cut = Time::md(733);
    assert_eq!(
        md.run_until(&mut Play, cut, &mut md.slot()),
        RunOutcome::Reached(cut)
    );
    let before = hash(&mut md);

    for key in ["table fingerprint", "host-event capacity"] {
        let mut bytes = original.clone();
        alter_identity(&mut bytes, |payload| {
            let at = payload
                .windows(key.len())
                .position(|name| name == key.as_bytes())
                .unwrap();
            payload[at + key.len() + 4] ^= 1;
        });
        assert_eq!(
            md.load_file(&bytes, &mut tools),
            Err(FileError::Identity(key))
        );
        assert_eq!(md.cut(), cut);
        assert_eq!(hash(&mut md), before);
    }

    let mut wrong_cut = original.clone();
    alter_identity(&mut wrong_cut, |payload| *payload.last_mut().unwrap() ^= 1);
    assert!(md.load_file(&wrong_cut, &mut tools).is_err());
    let mut damaged = original;
    *damaged.last_mut().unwrap() ^= 1;
    assert!(matches!(
        md.load_file(&damaged, &mut tools),
        Err(FileError::Checksum(_))
    ));
    assert_eq!(md.cut(), cut);
    assert_eq!(hash(&mut md), before);
}

// Selects element `i` of the array of structs entered by the step before.
const fn element(i: u16) -> u16 {
    0x8000 | i
}

// The value of one scalar: `path` holds the field id at each nesting level.
// An array of structs is entered at its first element unless the next step
// is an `element`.
fn alter_scalar(bytes: &mut [u8], tag: [u8; 4], path: &[u16], change: impl FnOnce(&mut [u8])) {
    let (chunk, end, value) = locate(bytes, tag, path);
    change(&mut bytes[value]);
    let checksum = xxh64(0, &bytes[chunk..end]);
    bytes[end..end + 8].copy_from_slice(&checksum.to_be_bytes());
}

fn scalar(bytes: &[u8], tag: [u8; 4], path: &[u16]) -> Vec<u8> {
    bytes[locate(bytes, tag, path).2].to_vec()
}

// The scalar chunk `tag` (its start and the end of its payload) and the
// bytes of the value at `path` in it.
fn locate(bytes: &[u8], tag: [u8; 4], path: &[u16]) -> (usize, usize, std::ops::Range<usize>) {
    let mut chunk = 22;
    let len = loop {
        let len = u32::from_be_bytes(bytes[chunk + 19..chunk + 23].try_into().unwrap()) as usize;
        if bytes[chunk..chunk + 4] == tag {
            break len;
        }
        chunk += 23 + len + 8;
    };
    let end = chunk + 23 + len;
    let (mut at, mut size) = (chunk + 23, len);
    for id in path {
        if id & 0x8000 != 0 {
            // Every element has the size of the first, which ends where its
            // field ids stop rising.
            let (mut field, mut last) = (at, 0);
            while field < at + size && u16::from_be_bytes([bytes[field], bytes[field + 1]]) > last {
                last = u16::from_be_bytes([bytes[field], bytes[field + 1]]);
                field += 7 + u32::from_be_bytes(bytes[field + 3..field + 7].try_into().unwrap())
                    as usize;
            }
            let element = field - at;
            assert!(
                usize::from(id & 0x7fff) < size / element,
                "element {id} of {path:?}"
            );
            at += usize::from(id & 0x7fff) * element;
            size = element;
            continue;
        }
        let mut field = at;
        while bytes[field..field + 2] != id.to_be_bytes() {
            assert!(field < at + size, "field {id} of {path:?}");
            field +=
                7 + u32::from_be_bytes(bytes[field + 3..field + 7].try_into().unwrap()) as usize;
        }
        size = u32::from_be_bytes(bytes[field + 3..field + 7].try_into().unwrap()) as usize;
        at = field + 7;
    }
    (chunk, end, at..at + size)
}

// A host reset pulse of 900 master ticks.
fn reset_pulse(md: &mut System<Md>, at: u64) {
    md.submit_reset(Time::md(at), true).unwrap();
    md.submit_reset(Time::md(at + 900), false).unwrap();
}

fn image_at(md: &mut System<Md>, edge: u64) -> Vec<u8> {
    let at = Time::md(edge);
    assert_eq!(
        md.run_until(&mut Play, at, &mut md.slot()),
        RunOutcome::Reached(at)
    );
    image(md)
}

// reference 174 O8 through the reader. Every forged image has valid framing and
// checksums and one scalar that belongs to another instant of the same
// machine. With the 68000's retry token moved, the image used to load as
// Exact and the next run never returned. The same happened inside a reset
// pulse when the board's settled capture for the Z80, or for a 68000 that
// STOP had parked, was the one before: the fuzz in the review of prior discussion
// found those two.
#[test]
#[allow(clippy::too_many_lines)] // Exercise the same refusal and recovery across the board images.
fn file_reader_refuses_a_cpu_that_disagrees_with_the_board() {
    let (board, rom, start) = workload("both");
    let mut source = support::machine(board, &rom, 1);
    // One whole pulse first, so each side holds a settled capture.
    reset_pulse(&mut source, start);
    // Stop where both CPUs have a request outstanding: the phase is the
    // first field of each of the three transaction records.
    let mut cut = start + 12_000;
    let running = loop {
        cut += 1;
        let mut bytes = image_at(&mut source, cut);
        let mut idle = true;
        alter_scalar(&mut bytes, *b"MD  ", &[1], |records| {
            let record = records.len() / 3;
            idle = records[7] == 0 || records[record + 7] == 0;
        });
        if !idle {
            break bytes;
        }
        assert!(cut < start + 12_500);
    };
    // Inside a second pulse both CPUs are held and its release is queued.
    reset_pulse(&mut source, cut + 100);
    let held = image_at(&mut source, cut + 466);
    // The same cut of a program whose 68000 sits in STOP.
    let (_, idle_rom, _) = workload("idle");
    let mut parked = support::machine(board, &idle_rom, 3);
    reset_pulse(&mut parked, start);
    reset_pulse(&mut parked, start + 12_100);
    let stopped = image_at(&mut parked, start + 12_466);

    let bump = |value: &mut [u8]| {
        let last = value.last_mut().unwrap();
        *last = last.wrapping_add(1);
    };
    // The board's settled reset captures are one u64 for each master. Put
    // back the capture a CPU had settled before the second pulse.
    let earlier = |master: usize| {
        move |value: &mut [u8]| {
            let capture = &mut value[master * 8..master * 8 + 8];
            assert_eq!(capture, 2_u64.to_be_bytes());
            capture.copy_from_slice(&1_u64.to_be_bytes());
        }
    };
    let refuses =
        |name, cartridge: &[u8], bytes: &[u8], tag, path: &[u16], change: &dyn Fn(&mut [u8])| {
            let mut md = support::machine(board, cartridge, 2);
            let mut tools = md.file_tools(0).unwrap();
            let live = Time::md(733);
            let mut recovery = md.slot();
            assert_eq!(
                md.run_until(&mut Play, live, &mut recovery),
                RunOutcome::Reached(live)
            );
            let before = hash(&mut md);
            let mut forged = bytes.to_vec();
            alter_scalar(&mut forged, tag, path, change);
            assert_eq!(
                md.load_file(&forged, &mut tools),
                Err(FileError::Scalar(top_core::StateError::InvalidScalar)),
                "{name}"
            );
            assert_eq!(md.cut(), live, "{name}");
            assert_eq!(hash(&mut md), before, "{name}");
            // The image itself loads and runs on, through the release.
            resume(&mut md, bytes);
            let end = Time::md(md.cut().edge + 20_000);
            assert_eq!(
                md.run_until(&mut Play, end, &mut recovery),
                RunOutcome::Reached(end)
            );
        };
    let retry_fields: [(_, _, &[u16]); 2] = [
        ("68000 retry token", *b"M68K", &[1, 16]),
        ("Z80 retry token", *b"Z80 ", &[1, 3]),
    ];
    for (name, tag, path) in retry_fields {
        refuses(name, &rom, &running, tag, path, &bump);
    }
    refuses(
        "reset capture edge",
        &rom,
        &running,
        *b"MD  ",
        &[7, 11],
        &bump,
    );
    refuses(
        "68000 reset capture",
        &rom,
        &held,
        *b"MD  ",
        &[8],
        &earlier(0),
    );
    refuses(
        "Z80 reset capture",
        &rom,
        &held,
        *b"MD  ",
        &[8],
        &earlier(1),
    );
    refuses(
        "parked 68000 reset capture",
        &idle_rom,
        &stopped,
        *b"MD  ",
        &[8],
        &earlier(0),
    );
}

// A Z80 whose opcode byte has arrived stands at the first micro-op of the
// form that byte selects. With its address one step further on, a File of
// container version 2 loaded as Exact and the next run stopped on a table
// edge that does not exist, in a release build too.
#[test]
fn file_reader_refuses_a_moved_step_under_a_decoded_z80_fetch() {
    let (board, rom, start) = workload("both");
    let mut source = support::machine(board, &rom, 1);
    let mut cut = start;
    let bytes = loop {
        cut += 1;
        let mut bytes = image_at(&mut source, cut);
        // The decode latch is set and the result latch holds the byte.
        let (mut decoding, mut arrived) = (0, 0);
        alter_scalar(&mut bytes, *b"Z80 ", &[1, 6], |value| decoding = value[0]);
        alter_scalar(&mut bytes, *b"Z80 ", &[1, 16], |value| arrived = value[0]);
        if decoding != 0 && arrived != 0 {
            break bytes;
        }
        assert!(cut < start + 2_000);
    };
    let mut md = support::machine(board, &rom, 2);
    let mut tools = md.file_tools(0).unwrap();
    let live = Time::md(733);
    assert_eq!(
        md.run_until(&mut Play, live, &mut md.slot()),
        RunOutcome::Reached(live)
    );
    let before = hash(&mut md);
    let mut forged = bytes.clone();
    alter_scalar(&mut forged, *b"Z80 ", &[2, 5], |step| {
        assert_eq!(step, [0, 0]);
        step[1] = 1;
    });
    assert!(md.load_file(&forged, &mut tools).is_err());
    assert_eq!(md.cut(), live);
    assert_eq!(hash(&mut md), before);
    resume(&mut md, &bytes);
    let end = Time::md(cut + 20_000);
    assert_eq!(
        md.run_until(&mut Play, end, &mut md.slot()),
        RunOutcome::Reached(end)
    );
}

// Load `bytes` with one scalar changed into a live machine: the reader
// refuses it and the machine is as it was. The image itself loads and runs.
fn assert_refused(
    name: &str,
    board: Board,
    cartridge: &[u8],
    bytes: &[u8],
    tag: [u8; 4],
    path: &[u16],
    change: &dyn Fn(&mut [u8]),
) {
    assert_refused_all(name, board, cartridge, bytes, &[(tag, path, change)]);
}

type Alteration<'a> = ([u8; 4], &'a [u16], &'a dyn Fn(&mut [u8]));

// `assert_refused` with several scalars changed.
fn assert_refused_all(
    name: &str,
    board: Board,
    cartridge: &[u8],
    bytes: &[u8],
    changes: &[Alteration<'_>],
) {
    let mut md = support::machine(board, cartridge, 2);
    let mut tools = md.file_tools(0).unwrap();
    let live = Time::md(733);
    assert_eq!(
        md.run_until(&mut Play, live, &mut md.slot()),
        RunOutcome::Reached(live)
    );
    let before = hash(&mut md);
    let mut forged = bytes.to_vec();
    for &(tag, path, change) in changes {
        alter_scalar(&mut forged, tag, path, change);
    }
    assert_eq!(
        md.load_file(&forged, &mut tools),
        Err(FileError::Scalar(top_core::StateError::InvalidScalar)),
        "{name}"
    );
    assert_eq!(md.cut(), live, "{name}");
    assert_eq!(hash(&mut md), before, "{name}");
    resume(&mut md, bytes);
    let end = Time::md(md.cut().edge + 20_000);
    assert_eq!(
        md.run_until(&mut Play, end, &mut md.slot()),
        RunOutcome::Reached(end)
    );
}

// `image_where` from the machine's own cut.
fn next_where(md: &mut System<Md>, wanted: impl Fn(&mut [u8]) -> bool) -> Vec<u8> {
    let from = md.cut().edge;
    image_where(md, from, wanted)
}

fn u64_at(value: &[u8]) -> u64 {
    u64::from_be_bytes(value[value.len() - 8..].try_into().unwrap())
}

// The first image after `from` and after the machine's cut, within 200,000
// edges, that `wanted` accepts.
fn image_where(md: &mut System<Md>, from: u64, wanted: impl Fn(&mut [u8]) -> bool) -> Vec<u8> {
    let from = from.max(md.cut().edge);
    (from + 1..from + 200_000)
        .map(|edge| image_at(md, edge))
        .find_map(|mut bytes| wanted(&mut bytes).then_some(bytes))
        .expect("no such cut")
}

// The same, stepping `step` edges at a time, within two NTSC fields.
fn image_every(md: &mut System<Md>, step: u64, wanted: impl Fn(&mut [u8]) -> bool) -> Vec<u8> {
    let from = md.cut().edge;
    (1..2 * 262 * 10_260 / step)
        .map(|i| image_at(md, from + i * step))
        .find_map(|mut bytes| wanted(&mut bytes).then_some(bytes))
        .expect("no such cut")
}

// F2b (reference 174 O11). The review of prior discussion found four classes of image that
// the reader accepted although no run reaches them: a Z80 sample state that
// disagrees with its record, a DMA hold without its arbiter's, an interrupt
// or bus-acknowledge level that disagrees with its source, and a chip
// deadline behind the cut. Loaded, they tripped a debug assertion or
// resumed differently under Play and Exact. Each test below takes valid
// cuts, changes one latch of that class and repairs the checksum, so only
// the reader's agreement rules stand between the image and the machine.
// Each image is refused before commit, the live machine keeps its cut and
// state hash, and the unchanged image loads and runs (`assert_refused`).

// The `both` program after one whole reset pulse, so both CPUs have left a
// settled reset. At this cut the Z80 is in a granted read with its sample
// due, and nothing holds the 68000 bus.
fn running() -> (Board, Vec<u8>, System<Md>, u64, Vec<u8>) {
    let (board, rom, start) = workload("both");
    let mut source = support::machine(board, &rom, 1);
    reset_pulse(&mut source, start);
    let cut = start + 12_000;
    let bytes = image_at(&mut source, cut);
    (board, rom, source, cut, bytes)
}

// A program whose Z80 disables interrupts and halts, so it stays dormant
// sampling between HALT dummy cycles.
fn halting() -> Vec<u8> {
    let mut rom = support::header();
    support::sound_boot(&mut rom, &[0xf3, 0x76]);
    support::emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    rom
}

// The first image, stepping `step` edges at a time, in which the VDP drives
// the Z80's INT. It rises on the first blank line, once a frame.
fn int_standing(md: &mut System<Md>, step: u64) -> Vec<u8> {
    image_every(md, step, |bytes| scalar(bytes, *b"MACH", &[4, 1]) == [1])
}

fn u64_value(value: &[u8]) -> u64 {
    u64::from_be_bytes(value.try_into().unwrap())
}

fn put(value: u64) -> impl Fn(&mut [u8]) {
    move |bytes: &mut [u8]| bytes.copy_from_slice(&value.to_be_bytes())
}

fn set(byte: u8) -> impl Fn(&mut [u8]) {
    move |value: &mut [u8]| *value.last_mut().unwrap() = byte
}

fn add(delta: u64) -> impl Fn(&mut [u8]) {
    move |value: &mut [u8]| {
        let sum = u64_value(value) + delta;
        value.copy_from_slice(&sum.to_be_bytes());
    }
}

// Z80 scalars: 1 the CPU, then 2 now, 4 pos (5 Finish, 7 HALT sampling),
// 6 decode, 14 next edge, 15 sample (1 state: 1 due, 2 taken; 2 edge;
// 3 inputs seen), 24 HALT, 25 bus acknowledge, 32 the effect it learned.
const Z80: [u8; 4] = *b"Z80 ";
// The board: 1 the three transaction records (1 phase, 2 request), 5 the
// bus arbiters, 6 modes, 7 reset lines, 9 BUSREQ and 10 BUSACK.
const BOARD: [u8; 4] = *b"MD  ";
// The board's timing chunk: 1 next dot, 2 last dot, 3 IPL and 4 INT as
// received (1 level, 3 change time), 5 the DMA master (3 its read, 5 hold).
const TIMING: [u8; 4] = *b"MACH";
// The VDP: 1 the raster (3 its V counter), 9 the DMA engine (1 its phase).
const VDP: [u8; 4] = *b"VDP ";
// The I/O chip: 1 the edge it has reached, 2 its ports (3 the serial
// interface, 10 its next bit).
const IO: [u8; 4] = *b"MDIO";
const Z80_PERIOD: u64 = 45;

// HACK-0006 is retired. A File saved while it was active can carry its bit in
// the fired mask (timing 7). A bit that was never a default is still refused.
#[test]
fn file_reader_accepts_the_retired_sat_hypothesis_bit() {
    let (board, rom, start) = workload("main");
    let mut source = support::machine(board, &rom, 1);
    let bytes = image_at(&mut source, start);
    let mut older = bytes.clone();
    alter_scalar(&mut older, TIMING, &[7], |mask| mask[1] |= 1 << 5);
    let mut md = support::machine(board, &rom, 2);
    resume(&mut md, &older);
    let end = Time::md(start + 20_000);
    assert_eq!(
        md.run_until(&mut Play, end, &mut md.slot()),
        RunOutcome::Reached(end)
    );
    let refused = |mask: &mut [u8]| mask[1] |= 1;
    assert_refused("H32 phase bit", board, &rom, &bytes, TIMING, &[7], &refused);
}

// Class 1. The Z80 takes an in-cycle sample at the record's sample edge,
// and holds what it read only once it has taken it.
#[test]
fn file_reader_refuses_a_z80_sample_that_disagrees_with_its_record() {
    let (board, rom, mut source, cut, running) = running();
    // At Finish, with the sample taken before the effect.
    let taken = image_where(&mut source, cut, |bytes| {
        scalar(bytes, Z80, &[1, 4]) == [5] && scalar(bytes, Z80, &[1, 15, 1]) == [2]
    });
    // In an internal cycle: no record, no form being decoded.
    let internal = image_where(&mut source, cut, |bytes| {
        scalar(bytes, Z80, &[1, 4]) == [4]
            && scalar(bytes, Z80, &[1, 6]) == [0]
            && scalar(bytes, BOARD, &[1, element(1), 1]) == [0]
    });
    let halt_rom = halting();
    let mut halting = support::machine(board, &halt_rom, 3);
    let halted = image_where(&mut halting, 32_000, |bytes| {
        scalar(bytes, Z80, &[1, 4]) == [7]
    });
    refuses_each(
        board,
        &[
            (
                "sample taken, dropped",
                &rom,
                &taken,
                Z80,
                &[1, 15, 1],
                &set(1),
            ),
            (
                "due sample holding inputs",
                &rom,
                &running,
                Z80,
                &[1, 15, 3, 1, 1],
                &set(1),
            ),
            (
                "record sampling off the in-cycle sample",
                &rom,
                &running,
                BOARD,
                &[1, element(1), 8],
                &|value: &mut [u8]| add(Z80_PERIOD)(&mut value[1..]),
            ),
            (
                "effect learned without an open wait",
                &rom,
                &running,
                Z80,
                &[1, 32],
                &|value| value.fill(0),
            ),
            (
                "internal cycle ending off its sample",
                &rom,
                &internal,
                Z80,
                &[1, 14],
                &add(Z80_PERIOD),
            ),
            (
                "HALT sampling without HALT",
                &halt_rom,
                &halted,
                Z80,
                &[1, 24],
                &set(0),
            ),
        ],
    );
}

// Class 2. The DMA master holds the 68000 bus exactly while the arbiter
// records its hold, only while the VDP requests the bus, and its read is
// the one in its transaction record.
#[test]
fn file_reader_refuses_a_dma_hold_without_its_arbiters() {
    let (board, rom, _, _, running) = running();
    let (_, video_rom, start) = workload("video");
    let mut dma = support::machine(board, &video_rom, 4);
    let holding = image_where(&mut dma, start, |bytes| {
        scalar(bytes, TIMING, &[5, 5]) == [1]
    });
    // A read posted to the bus, so its record is live.
    let reading = image_where(&mut dma, start, |bytes| {
        scalar(bytes, TIMING, &[5, 3])[0] == 1 && scalar(bytes, BOARD, &[1, element(2), 1]) != [0]
    });
    refuses_each(
        board,
        &[
            (
                "DMA hold without the arbiter's",
                &rom,
                &running,
                TIMING,
                &[5, 5],
                &set(1),
            ),
            (
                "arbiter hold without the DMA's",
                &video_rom,
                &holding,
                BOARD,
                &[5, 4],
                &set(0),
            ),
            (
                "hold with no VDP bus request",
                &video_rom,
                &holding,
                VDP,
                &[9, 1],
                &set(0),
            ),
            (
                "DMA read other than its record's",
                &video_rom,
                &reading,
                BOARD,
                &[1, element(2), 2, 2],
                &|value| value[3] ^= 1,
            ),
        ],
    );
}

// Class 3. The 68000's IPL is the level the VDP's pending interrupts
// drive. The Z80's INT stands only on the first blank line, where the
// raster raised it (the rule F2b adds). The Z80's bus acknowledge and the
// board's BUSACK line agree.
#[test]
fn file_reader_refuses_a_level_that_disagrees_with_its_source() {
    let (board, rom, mut source, _, running) = running();
    let blank = int_standing(&mut source, 2_000);
    let v = scalar(&blank, VDP, &[1, 3]);
    assert!(v == [0, 224] || v == [0, 240], "{v:?}");
    refuses_each(
        board,
        &[
            (
                "68000 IPL above the VDP's",
                &rom,
                &running,
                TIMING,
                &[3, 1],
                &set(6),
            ),
            (
                "Z80 INT outside the first blank line",
                &rom,
                &running,
                TIMING,
                &[4, 1],
                &set(1),
            ),
            (
                "V counter moved under a standing INT",
                &rom,
                &blank,
                VDP,
                &[1, 3],
                &set(225),
            ),
            (
                "Z80 bus acknowledge without the board's",
                &rom,
                &running,
                Z80,
                &[1, 25],
                &set(1),
            ),
            (
                "board bus acknowledge without the Z80's",
                &rom,
                &running,
                BOARD,
                &[10, 1],
                &set(1),
            ),
        ],
    );
}

// Class 4. Every chip's next change is at or after the cut and nothing
// changed after it. A dormant Z80 stands where only a wake or its inputs
// move it, and holding the bus its clock stops at the cut.
#[test]
#[allow(clippy::too_many_lines)] // One table of forgeries.
fn file_reader_refuses_a_deadline_behind_the_cut() {
    let (board, rom, _, cut, running) = running();
    let last_dot = u64_value(&scalar(&running, TIMING, &[2]));
    // A program that never releases the Z80, which stays dormant in reset.
    let (_, main_rom, start) = workload("main");
    let mut idle = support::machine(board, &main_rom, 3);
    let in_reset = image_at(&mut idle, start);
    // The 68000 loading the Z80's program: the Z80 is dormant holding the bus.
    let mut boot = support::machine(board, &rom, 3);
    let holding = image_where(&mut boot, 0, |bytes| {
        scalar(bytes, Z80, &[1, 25]) == [1] && scalar(bytes, BOARD, &[6])[1] == 2
    });
    let past = (boot.cut().edge / Z80_PERIOD + 2) * Z80_PERIOD;
    // A halted Z80 with interrupts off while the VDP drives INT.
    let halt_rom = halting();
    let mut halting = support::machine(board, &halt_rom, 4);
    let halted = int_standing(&mut halting, 2_000);
    refuses_each(
        board,
        &[
            (
                "I/O output change behind the cut",
                &rom,
                &running,
                IO,
                &[2, 3, 10],
                &put(cut - 1),
            ),
            (
                "next dot behind the cut",
                &rom,
                &running,
                TIMING,
                &[1],
                &put(cut - 1),
            ),
            (
                "last dot at the cut",
                &rom,
                &running,
                TIMING,
                &[2],
                &put(cut),
            ),
            (
                "dot longer than 30 ticks",
                &rom,
                &running,
                TIMING,
                &[1],
                &put(last_dot + 31),
            ),
            (
                "I/O chip past the cut",
                &rom,
                &running,
                IO,
                &[1],
                &put(cut + 1),
            ),
            (
                "BUSREQ changed after the cut",
                &rom,
                &running,
                BOARD,
                &[9, 3, 2],
                &put(cut + 1),
            ),
            (
                "IPL changed after the cut",
                &rom,
                &running,
                TIMING,
                &[3, 3, 2],
                &put(cut + 1),
            ),
            (
                "Z80 reset changed after the cut",
                &rom,
                &running,
                BOARD,
                &[7, element(1), 3, 2],
                &put(cut + 1),
            ),
            (
                "dormant Z80 out of reset",
                &main_rom,
                &in_reset,
                Z80,
                &[1, 4],
                &set(0),
            ),
            (
                "dormant Z80 clock past the cut",
                &rom,
                &holding,
                Z80,
                &[1, 2],
                &put(past),
            ),
            (
                "dormant Z80 its inputs would wake",
                &halt_rom,
                &halted,
                Z80,
                &[1, 1, 17],
                &set(1),
            ),
        ],
    );
}

type Forgery<'a> = (
    &'a str,
    &'a [u8],
    &'a [u8],
    [u8; 4],
    &'a [u16],
    &'a dyn Fn(&mut [u8]),
);

fn refuses_each(board: Board, forgeries: &[Forgery]) {
    for &(name, cartridge, bytes, tag, path, change) in forgeries {
        assert_refused(name, board, cartridge, bytes, tag, path, change);
    }
}

// Latches beyond the four classes that the same fuzz found: the TAS lock
// stands exactly from a read-modify-write's read grant to its write grant,
// and a release wake is cleared once the release has been seen.
#[test]
fn file_reader_refuses_latches_that_disagree_with_their_sources() {
    let (board, rom, _, _, running) = running();
    refuses_each(
        board,
        &[
            ("TAS lock", &rom, &running, BOARD, &[5, 3], &set(1)),
            (
                "68000 release wake",
                &rom,
                &running,
                BOARD,
                &[23],
                &|value| value[0] = 1,
            ),
        ],
    );
}

// A DMA fill, then 128K mode, then a data-port write granted while the
// fill runs (as `x-fill-wide` in the File robustness sweep).
fn fill_then_wide() -> Vec<u8> {
    let mut rom = support::header();
    for word in [0x8154, 0x8f02, 0x9301, 0x9400, 0x9780, 0x4000, 0x0080] {
        support::write(&mut rom, 0xc0_0004, word, true);
    }
    support::write(&mut rom, 0xc0_0000, 0x1100, true);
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

// Review of prior discussion. The 68000's data-port write is granted while the fill
// is supported, and a DMA slot before its effect makes the fill
// unsupported (128K mode). The write still has its FIFO entry and lands.
// The reader used to ask for a port ready for a new write, which an
// unsupported DMA never is, and refused these valid cuts.
#[test]
fn a_scheduled_vdp_write_loads_after_its_dma_turns_unsupported() {
    let rom = fill_then_wide();
    let mut source = support::machine(Board::EARLY_NTSC, &rom, 1);
    let mut loaded = support::machine(Board::EARLY_NTSC, &rom, 2);
    for edge in [5_911, 5_937, 5_964] {
        let bytes = image_at(&mut source, edge);
        // The first field of the VDP's `dma` (9) is its phase: Unsupported.
        assert_eq!(
            vdp_field(&bytes, 9)[..8],
            [0, 1, 13, 0, 0, 0, 1, 6],
            "cut {edge}"
        );
        resume(&mut loaded, &bytes);
        let end = Time::md(edge + 20_000);
        assert_eq!(
            loaded.run_until(&mut Play, end, &mut loaded.slot()),
            RunOutcome::Reached(end)
        );
    }
    let end = Time::md(25_964);
    assert_eq!(
        source.run_until(&mut Play, end, &mut source.slot()),
        RunOutcome::Reached(end)
    );
    assert_eq!(hash(&mut source), hash(&mut loaded));
}

// Review of prior discussion: one forged image for each load check that no earlier
// test isolated. Each image changes the scalars one check is about, and
// whatever else would let a neighbouring check refuse it first, so that
// with that one check gone the image loads. The Z80 runs `both`'s
// program (LD HL / INC (HL) / JR), whose JR has internal cycles, or a DI /
// HALT. In the second half the 68000 reads a quiet VDP or writes under a
// DMA fill.
#[test]
fn file_reader_refuses_z80_states_each_check_isolates() {
    const Z80: [u8; 4] = *b"Z80 ";
    const PERIOD: u64 = 45;
    let (board, rom, start) = workload("both");
    let mut source = support::machine(board, &rom, 1);
    reset_pulse(&mut source, start);
    image_at(&mut source, start + 12_000);
    let pos = |bytes: &[u8]| scalar(bytes, Z80, &[1, 4])[0];
    let sample = |bytes: &[u8], id| scalar(bytes, Z80, &[1, 15, id]);
    // Bus request and INT seen low: the other inputs are always at rest.
    let seen_quiet = |bytes: &[u8]| {
        [1, 2]
            .iter()
            .all(|line| scalar(bytes, Z80, &[1, 15, 3, *line, 1]) == [0])
    };
    let set = |byte: u8| move |value: &mut [u8]| *value.last_mut().unwrap() = byte;
    let none = |value: &mut [u8]| value.fill(0);
    let refuses = |name, cartridge: &[u8], bytes: &[u8], changes: &[Alteration<'_>]| {
        assert_refused_all(name, board, cartridge, bytes, changes);
    };

    // An internal cycle (InCycle, no decode, no result) ends one clock
    // after its sample.
    let internal = next_where(&mut source, |bytes| {
        pos(bytes) == 4
            && scalar(bytes, Z80, &[1, 6]) == [0]
            && scalar(bytes, Z80, &[1, 16])[0] == 0
            && u64_at(&scalar(bytes, Z80, &[1, 14])) == u64_at(&sample(bytes, 2)) + PERIOD
    });
    let later = u64_at(&scalar(&internal, Z80, &[1, 14])) + PERIOD;
    refuses(
        "internal cycle end",
        &rom,
        &internal,
        &[(Z80, &[1, 14], &|value: &mut [u8]| {
            value.copy_from_slice(&later.to_be_bytes());
        })],
    );
    // A sample that is not due holds no inputs, and one never due no edge.
    let undue = next_where(&mut source, |bytes| {
        sample(bytes, 1) == [0] && seen_quiet(bytes)
    });
    refuses(
        "undue sample inputs",
        &rom,
        &undue,
        &[(Z80, &[1, 15, 3, 1, 1], &set(1))],
    );
    refuses(
        "undue sample edge",
        &rom,
        &undue,
        &[(Z80, &[1, 15, 2], &set(45))],
    );
    // At Finish the Z80 holds its sample exactly when the record's sample
    // edge came before the effect. Its inputs are quiet, so the undue
    // sample above does not refuse it first.
    let finished = next_where(&mut source, |bytes| {
        pos(bytes) == 5 && sample(bytes, 1) == [2]
    });
    refuses(
        "Z80 sample owed at Finish",
        &rom,
        &finished,
        &[
            (Z80, &[1, 15, 1], &set(1)),
            (Z80, &[1, 15, 3, 1, 1], &set(0)),
            (Z80, &[1, 15, 3, 2, 1], &set(0)),
        ],
    );
    // In its cycle the Z80 knows the effect its record holds. (At Finish
    // its clock stands on that effect, which `validate` checks first.)
    let known = next_where(&mut source, |bytes| {
        pos(bytes) == 4
            && scalar(bytes, Z80, &[1, 16])[0] == 0
            && scalar(bytes, Z80, &[1, 32])[0] == 1
    });
    refuses(
        "Z80 effect forgotten",
        &rom,
        &known,
        &[(Z80, &[1, 32], &none)],
    );

    // Only a halted Z80 samples between HALT dummy cycles.
    let mut halting = support::header();
    support::sound_boot(&mut halting, &[0xf3, 0x76]);
    support::emit(&mut halting, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    let mut halted = support::machine(board, &halting, 5);
    let at_halt = next_where(&mut halted, |bytes| pos(bytes) == 7);
    refuses(
        "HALT sample without HALT",
        &halting,
        &at_halt,
        &[(Z80, &[1, 24], &set(0))],
    );
}

// A dormant Z80 stands in reset, HALT sampling or holding the bus (the
// review's M23), isolated as in the test above.
#[test]
fn file_reader_refuses_a_dormant_z80_off_its_position() {
    const Z80: [u8; 4] = *b"Z80 ";
    const PERIOD: u64 = 45;
    let (board, _, start) = workload("both");
    let set = |byte: u8| move |value: &mut [u8]| *value.last_mut().unwrap() = byte;
    let refuses = |name, cartridge: &[u8], bytes: &[u8], changes: &[Alteration<'_>]| {
        assert_refused_all(name, board, cartridge, bytes, changes);
    };
    // The forged Z80 leaves reset with a wake scheduled, so `stays_dormant`
    // is not asked. Out of reset it awaits no release either (reference 251), so the
    // board's wait goes too.
    let (_, main_rom, _) = workload("main");
    let mut idle = support::machine(board, &main_rom, 3);
    let dormant = image_at(&mut idle, start);
    assert_eq!(scalar(&dormant, *b"MD  ", &[23]), [0, 1, 0]);
    let wake = (start / PERIOD + 10) * PERIOD;
    refuses(
        "dormant Z80 off its position",
        &main_rom,
        &dormant,
        &[
            (Z80, &[1, 4], &set(0)),
            (*b"MD  ", &[23], &|value: &mut [u8]| value[1] = 0),
            (*b"MD  ", &[12], &|value: &mut [u8]| {
                value[0] = 1;
                value[1..].copy_from_slice(&wake.to_be_bytes());
            }),
        ],
    );
}

// The board and VDP half of the test above.
#[test]
fn file_reader_refuses_board_and_vdp_states_each_check_isolates() {
    let (board, _, start) = workload("both");
    let set = |byte: u8| move |value: &mut [u8]| *value.last_mut().unwrap() = byte;
    let refuses = |name, cartridge: &[u8], bytes: &[u8], changes: &[Alteration<'_>]| {
        assert_refused_all(name, board, cartridge, bytes, changes);
    };

    // The DMA master holds the bus only while the VDP requests it.
    let (_, video_rom, _) = workload("video");
    let mut dma = support::machine(board, &video_rom, 4);
    image_at(&mut dma, start);
    let holding = next_where(&mut dma, |bytes| scalar(bytes, *b"MACH", &[5, 5]) == [1]);
    refuses(
        "DMA hold without a bus request",
        &video_rom,
        &holding,
        &[(*b"VDP ", &[9, 1], &set(0))],
    );
    // An open data-port read finds no word buffered.
    let mut quiet = support::header();
    // MOVE.W #$10,D1 / DBRA D1,* / MOVE.W $C00000,D0 / BRA *
    support::emit(
        &mut quiet,
        &[
            0x323c, 0x0010, 0x51c9, 0xfffe, 0x3039, 0x00c0, 0x0000, 0x60fe,
        ],
    );
    let mut reader = support::machine(board, &quiet, 6);
    let open_read = next_where(&mut reader, |bytes| {
        scalar(bytes, *b"MD  ", &[1, 1]) == [2]
            && scalar(bytes, *b"MD  ", &[1, 7])[0] == 0
            && scalar(bytes, *b"VDP ", &[5]) == [0]
    });
    refuses(
        "open VDP read with a word buffered",
        &quiet,
        &open_read,
        &[(*b"VDP ", &[7], &|value: &mut [u8]| {
            value.copy_from_slice(&[1, 0x12, 0x34]);
        })],
    );
    // A scheduled data-port write finds the port unlocked.
    let fill = fill_then_wide();
    let mut writer = support::machine(board, &fill, 7);
    let scheduled = image_at(&mut writer, 5_911);
    assert_eq!(scalar(&scheduled, *b"MD  ", &[1, 7])[0], 1);
    refuses(
        "scheduled VDP write into a locked port",
        &fill,
        &scheduled,
        &[(*b"VDP ", &[8], &set(1))],
    );
}

// reference 174 O11. Play and Exact used to leave different scheduling latches at a
// cut after a host reset released a CPU: Play could take the capture and
// leave reset in one call, Exact settled the release at its next entry. A
// File now writes those latches in one spelling, so the images are equal.
#[test]
fn play_and_exact_save_one_image_after_a_reset_release() {
    let (board, rom, start) = workload("main");
    let mut source = support::machine(board, &rom, 1);
    let base = Time::md(start + 50_000);
    assert_eq!(
        source.run_until(&mut Play, base, &mut source.slot()),
        RunOutcome::Reached(base)
    );
    source
        .submit_reset(Time::md(base.edge + 500), true)
        .unwrap();
    source
        .submit_reset(Time::md(base.edge + 530), false)
        .unwrap();
    let bytes = image(&source);
    let mut play = support::machine(board, &rom, 2);
    let mut exact = support::machine(board, &rom, 3);
    for edge in (base.edge + 400..base.edge + 1_400).step_by(7) {
        resume(&mut play, &bytes);
        resume(&mut exact, &bytes);
        let at = Time::md(edge);
        assert_eq!(
            play.run_until(&mut Play, at, &mut play.slot()),
            RunOutcome::Reached(at)
        );
        assert_eq!(
            exact.run_until(
                &mut Inspect::trace(Silent, TableKind::Exact),
                at,
                &mut exact.slot()
            ),
            RunOutcome::Reached(at)
        );
        assert_eq!(image(&play), image(&exact), "cut {edge}");
        assert_eq!(hash(&mut play), hash(&mut exact), "cut {edge}");
    }
}

// These are wire-contract assertions as well as replay checks. Losing a
// field from scalars() can make BOTH the state hash and the File forget it.
fn vdp_field(image: &[u8], id: u16) -> &[u8] {
    let mut chunks = &image[22..];
    loop {
        let n = u32::from_be_bytes(chunks[19..23].try_into().unwrap()) as usize;
        if &chunks[..4] == b"VDP " {
            let mut fields = &chunks[23..23 + n];
            loop {
                let len = u32::from_be_bytes(fields[3..7].try_into().unwrap()) as usize;
                if fields[..2] == id.to_be_bytes() {
                    return &fields[7..7 + len];
                }
                fields = &fields[7 + len..];
            }
        }
        chunks = &chunks[23 + n + 8..];
    }
}

fn vdp_port_cut(locked: bool) {
    let mut rom = support::header();
    let control = 0xc0_0004;
    support::write(&mut rom, control, 0x8104, true);
    for cmd in [0x4000, 0] {
        support::write(&mut rom, control, cmd, true);
    }
    support::write(&mut rom, 0xc0_0000, 0x1234, true);
    if !locked {
        // Request a VRAM read, then let its two slots fill the buffer before
        // the CPU asserts the read strobe (MOVEQ #120,D1 / DBRA D1,.).
        for cmd in [0, 0] {
            support::write(&mut rom, control, cmd, true);
        }
        support::emit(&mut rom, &[0x7278, 0x51c9, 0xfffe]);
    }
    // Reading with the write command still selected locks the port.
    support::emit(&mut rom, &[0x33f9, 0x00c0, 0, 0x00ff, 0, 0x60fe]);
    let open = |id| support::machine(Board::EARLY_NTSC, &rom, id);
    let mut source = open(1);
    let cut = Time::md(5_000);
    assert_eq!(
        source.run_until(&mut Play, cut, &mut source.slot()),
        RunOutcome::Reached(cut)
    );
    let bytes = image(&source);
    if locked {
        assert_eq!(vdp_field(&bytes, 8), [1]);
    } else {
        assert_eq!(vdp_field(&bytes, 7), [1, 0x12, 0x34]);
    }
    assert_eq!(&source.work_ram()[..2], &[0, 0]);
    let mut loaded = open(2);
    resume(&mut loaded, &bytes);
    let end = Time::md(30_000);
    for md in [&mut source, &mut loaded] {
        assert_eq!(
            md.run_until(&mut Play, end, &mut md.slot()),
            RunOutcome::Reached(end)
        );
        assert_eq!(
            &md.work_ram()[..2],
            if locked { &[0, 0] } else { &[0x12, 0x34] }
        );
    }
    assert_eq!(hash(&mut source), hash(&mut loaded));
}

#[test]
fn locked_vdp_file_cut() {
    vdp_port_cut(true);
}

#[test]
fn buffered_vdp_file_cut() {
    vdp_port_cut(false);
}

#[test]
fn older_mdio_files_migrate_existing_attachments() {
    let (board, rom, _) = workload("inline");
    let mut source = support::machine(board, &rom, 1);
    source
        .submit_input(
            Time::md(10),
            top_io::PortId::Two,
            top_io::Event::Attach(top_io::Attachment::single(
                top_io::Accessory::SaturnKeyboard,
                0,
            )),
        )
        .unwrap();
    let current = image_at(&mut source, 200_001);

    // The XBAND keyboard came with v2 (field 12), the Activator with v3 (13).
    for (version, layout, first) in [
        (1, 0xcad6_54e7_ac7e_aa5a_u64, 12),
        (2, 0xeb01_5abe_1563_2681, 13),
    ] {
        let old = downgrade_io(&current, version, layout, first);
        let mut restored = support::machine(board, &rom, 2);
        let mut tools = restored.file_tools(0).unwrap();
        assert_eq!(
            restored.load_file(&old, &mut tools).unwrap().compatibility,
            Compatibility::Migrated
        );
        assert_eq!(
            restored.accessory(top_io::PortId::Two),
            top_io::Accessory::SaturnKeyboard
        );
        assert_eq!(hash(&mut restored), hash(&mut source));
    }
}

/// An older MDIO chunk: every port loses the peripheral fields from `first`
/// on. The original file's other chunks and identity stay.
fn downgrade_io(current: &[u8], version: u16, layout: u64, first: u16) -> Vec<u8> {
    let mut old = current.to_vec();
    let (chunk, end, ports) = locate(&old, IO, &[2]);
    let mut removed = 0;
    for index in (0..3).rev() {
        let (_, _, peripheral) = locate(&old, IO, &[2, element(index), 4]);
        let (_, _, field) = locate(&old, IO, &[2, element(index), 4, first]);
        let start = field.start - 7;
        let size = peripheral.end - start;
        let old_len = u32::try_from(peripheral.len() - size).unwrap();
        old[peripheral.start - 4..peripheral.start].copy_from_slice(&old_len.to_be_bytes());
        old.drain(start..peripheral.end);
        removed += size;
    }
    let old_len = u32::try_from(ports.len() - removed).unwrap();
    old[ports.start - 4..ports.start].copy_from_slice(&old_len.to_be_bytes());
    let end = end - removed;
    old[chunk + 9..chunk + 11].copy_from_slice(&version.to_be_bytes());
    old[chunk + 11..chunk + 19].copy_from_slice(&layout.to_be_bytes());
    let len = u32::try_from(end - chunk - 23).unwrap();
    old[chunk + 19..chunk + 23].copy_from_slice(&len.to_be_bytes());
    let sum = xxh64(0, &old[chunk..end]);
    old[end..end + 8].copy_from_slice(&sum.to_be_bytes());
    old
}

fn downgrade_clock(old: &mut Vec<u8>, version: u16, first_missing: u16, layout: u64) {
    let (chunk, end, history) = locate(old, *b"MACH", &[first_missing]);
    let before_history = history.start - 7;
    old.drain(before_history..end);
    old[chunk + 9..chunk + 11].copy_from_slice(&version.to_be_bytes());
    old[chunk + 11..chunk + 19].copy_from_slice(&layout.to_be_bytes());
    let len = u32::try_from(before_history - chunk - 23).unwrap();
    old[chunk + 19..chunk + 23].copy_from_slice(&len.to_be_bytes());
    let sum = xxh64(0, &old[chunk..before_history]);
    old[before_history..before_history + 8].copy_from_slice(&sum.to_be_bytes());
}

/// A low audible tone, so reseeding a filter at a cut changes the PCM.
fn board_tone(pal: bool, pbc: bool, id: u64) -> System<Md> {
    let tone = [0x80_u8, 0x10, 0x90];
    if pbc {
        let mut cart = vec![0; 16384];
        for (instruction, byte) in cart.chunks_exact_mut(4).zip(tone) {
            instruction.copy_from_slice(&[0x3e, byte, 0xd3, 0x7f]);
        }
        cart[12..14].copy_from_slice(&[0x18, 0xfe]);
        return System::load_pbc(
            top_core::PbcHost::Md1,
            pal,
            false,
            top_core::PbcMedia::cartridge(
                cart.into_boxed_slice(),
                top_core::cartridge::sms::Board::LINEAR,
            ),
            MdOptions::default(),
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap();
    }
    let mut rom = support::header();
    for byte in tone {
        support::write(&mut rom, 0x00c0_0011, u16::from(byte), false);
    }
    support::emit(&mut rom, &[0x60fe]);
    support::machine(
        Board {
            pal,
            ..Board::EARLY_NTSC
        },
        &rom,
        id,
    )
}

#[test]
fn board_filter_keeps_pcm_and_file_bytes_across_splits_and_loads() {
    for pal in [false, true] {
        for pbc in [false, true] {
            let mut plain = board_tone(pal, pbc, 1);
            let mut bypass = Streams::default();
            record(&mut plain, &mut Play, 900_007, &mut bypass);
            for board in [MdBoardFilter::COMMON, MdBoardFilter::Model2Va1] {
                let mut whole = board_tone(pal, pbc, 1);
                whole.set_board_filter(board);
                let mut expected = Streams::default();
                record(&mut whole, &mut Play, 900_007, &mut expected);
                assert_ne!(expected.audio.0, bypass.audio.0);
                let mut split = board_tone(pal, pbc, 1);
                split.set_board_filter(board);
                let mut actual = Streams::default();
                for cut in [71_013, 185_007, 421_373] {
                    record(&mut split, &mut Play, cut, &mut actual);
                    let saved = image(&split);
                    assert_eq!(scalar(&saved, *b"MACH", &[16, 2]), [1]);
                    split = board_tone(pal, pbc, 1);
                    resume(&mut split, &saved);
                    assert_eq!(split.board_filter(), board);
                    split.set_board_filter(board);
                }
                record(&mut split, &mut Play, 900_007, &mut actual);
                assert_eq!(actual.audio.0, expected.audio.0);
                assert_eq!(image(&split), image(&whole));
            }
        }
    }
}

#[test]
fn board_filter_host_edits_only_change_the_saved_filter() {
    let mut reference = board_tone(false, false, 1);
    let mut edited = board_tone(false, false, 1);
    edited.set_board_filter(MdBoardFilter::Cdx);
    for (cut, mask) in [(200_007, 15), (400_003, 14), (500_001, 13), (701_003, 15)] {
        edited.set_audio_mix(MdAudioMix {
            fm_percent: 55,
            psg_percent: 150,
            psg_enabled: mask,
            ..MdAudioMix::VA3
        });
        for md in [&mut reference, &mut edited] {
            record(md, &mut Play, cut, &mut Streams::default());
        }
        assert_eq!(hash(&mut edited), hash(&mut reference));
        let base = image(&reference);
        let mut saved = image(&edited);
        assert_eq!(scalar(&saved, *b"MACH", &[16, 2]), [u8::from(mask == 15)]);
        let bypass = scalar(&base, *b"MACH", &[16]);
        alter_scalar(&mut saved, *b"MACH", &[16], |v| v.copy_from_slice(&bypass));
        assert_eq!(saved, base);
    }
}

#[test]
fn switching_muted_channels_reseeds_the_audible_board_filter() {
    let mut live = board_tone(false, false, 1);
    live.set_board_filter(MdBoardFilter::COMMON);
    // Tone 0 is audible while tone 1 is muted.
    live.set_audio_mix(MdAudioMix {
        psg_enabled: 0b1101,
        ..MdAudioMix::VA3
    });
    record(&mut live, &mut Play, 400_003, &mut Streams::default());

    // A restore has no temporary audible history. Switching the mute
    // directly to tone 0 must give the same PCM from the first sample.
    let mut fresh = board_tone(false, false, 1);
    resume(&mut fresh, &image(&live));
    let after_switch = |md: &mut System<Md>| {
        md.set_audio_mix(MdAudioMix {
            psg_enabled: 0b1110,
            ..MdAudioMix::VA3
        });
        let mut streams = Streams::default();
        record(md, &mut Play, 500_001, &mut streams);
        streams.audio.0
    };
    let expected = after_switch(&mut fresh);
    assert!(!expected.is_empty());
    assert_eq!(after_switch(&mut live), expected);
}

#[test]
fn switching_boards_between_muted_samples_drops_the_old_history() {
    let mut live = board_tone(false, false, 1);
    let mix = MdAudioMix {
        psg_enabled: 0b1101,
        ..MdAudioMix::VA3
    };
    live.set_audio_mix(mix);
    live.set_board_filter(MdBoardFilter::COMMON);
    record(&mut live, &mut Play, 400_003, &mut Streams::default());
    let mut fresh = board_tone(false, false, 1);
    resume(&mut fresh, &image(&live));
    fresh.set_audio_mix(mix);
    live.set_board_filter(MdBoardFilter::Bypass);
    live.set_board_filter(MdBoardFilter::COMMON);

    let mut actual = Streams::default();
    let mut expected = Streams::default();
    record(&mut live, &mut Play, 500_001, &mut actual);
    record(&mut fresh, &mut Play, 500_001, &mut expected);
    assert!(!expected.audio.0.is_empty());
    assert_eq!(actual.audio.0, expected.audio.0);
}

#[test]
fn filterless_files_keep_their_original_pcm_instead_of_the_live_board() {
    use top_audio::MdProjection;
    for (version, layout) in [
        (1_u16, 0xedb0_aa37_35d9_e5f5),
        (2, 0xda8f_01fc_bec8_5c8a),
        (3, 0xe0b3_72b2_e884_9d66),
        (4, 0x0b83_325f_0889_0696),
        (5, 0xadfa_bd24_bea3_8a22),
        (6, 0x02cc_121c_1ffc_6a56),
        (7, 0x02cc_121c_1ffc_6a56),
    ] {
        // At power-on the histories absent from early Files are empty.
        let mut source = board_tone(false, false, 1);
        let mut initial = image(&source);
        let projection = match version {
            1..=4 => MdProjection::RawSlots,
            5 => MdProjection::CompleteFrames,
            _ => MdProjection::Reference,
        };
        alter_scalar(&mut initial, *b"MACH", &[15], |v| v[0] = projection as u8);
        resume(&mut source, &initial);
        downgrade_clock(&mut initial, version, (10 + version).min(16), layout);
        let mut loaded = board_tone(false, false, 2);
        loaded.set_board_filter(MdBoardFilter::Cdx);
        let mut tools = loaded.file_tools(0).unwrap();
        loaded.load_file(&initial, &mut tools).unwrap();
        assert_eq!(loaded.board_filter(), MdBoardFilter::Bypass);
        assert_eq!(loaded.audio_projection(), projection);
        let mut expected = Streams::default();
        let mut actual = Streams::default();
        record(&mut source, &mut Play, 500_001, &mut expected);
        record(&mut loaded, &mut Play, 500_001, &mut actual);
        assert_eq!(actual.audio.0, expected.audio.0, "MACH v{version}");
    }
}

#[test]
fn v8_native_clock_payload_migrates_to_v9() {
    let (board, rom, _) = workload("inline");
    let mut source = support::machine(board, &rom, 1);
    let mut old = image_at(&mut source, 200_001);
    let (chunk, end, _) = locate(&old, *b"MACH", &[]);
    let version = chunk + 9..chunk + 11;
    assert_eq!(old[version.clone()], 9_u16.to_be_bytes());
    // Both versions use the same payload. Keep the enclosing epoch so
    // that the chunk migration alone must mark this File as migrated.
    assert_eq!(
        old[chunk + 11..chunk + 19],
        0x1889_41e2_8fcb_7f55_u64.to_be_bytes()
    );
    old[version.clone()].copy_from_slice(&8_u16.to_be_bytes());
    let checksum = xxh64(0, &old[chunk..end]);
    old[end..end + 8].copy_from_slice(&checksum.to_be_bytes());

    let mut restored = support::machine(board, &rom, 2);
    let mut tools = restored.file_tools(0).unwrap();
    assert_eq!(
        restored.load_file(&old, &mut tools).unwrap().compatibility,
        Compatibility::Migrated
    );
    assert_eq!(restored.cut(), source.cut());
    assert_eq!(hash(&mut restored), hash(&mut source));
    assert_eq!(image(&restored)[version], 9_u16.to_be_bytes());
}

#[test]
fn filterless_clock_chunks_migrate_to_the_bypassed_board_filter() {
    // Revisions 6 and 7 share one payload, which ends before the board
    // output filter (field 16). A machine that never selected a board
    // saves that filter bypassed and unseeded, so the migrated state
    // equals the source.
    for version in [6_u16, 7] {
        let (board, rom, _) = workload("inline");
        let mut source = support::machine(board, &rom, 1);
        let mut old = image_at(&mut source, 200_001);
        let (chunk, _, _) = locate(&old, *b"MACH", &[]);
        downgrade_clock(&mut old, version, 16, 0x02cc_121c_1ffc_6a56);

        let mut restored = support::machine(board, &rom, 2);
        let mut tools = restored.file_tools(0).unwrap();
        assert_eq!(
            restored.load_file(&old, &mut tools).unwrap().compatibility,
            Compatibility::Migrated
        );
        assert_eq!(restored.cut(), source.cut());
        assert_eq!(hash(&mut restored), hash(&mut source));
        assert_eq!(image(&restored)[chunk + 9..chunk + 11], 9_u16.to_be_bytes());
    }
}

#[test]
fn prior_clock_chunks_migrate_missing_mixer_history() {
    for (version, first_missing, layout) in [
        (1u16, 11, 0xedb0_aa37_35d9_e5f5_u64),
        (2, 12, 0xda8f_01fc_bec8_5c8a),
        (3, 13, 0xe0b3_72b2_e884_9d66),
        (4, 14, 0x0b83_325f_0889_0696),
        (5, 15, 0xadfa_bd24_bea3_8a22),
    ] {
        let (board, rom, _) = workload("inline");
        let mut source = support::machine(board, &rom, 1);
        let mut old = image_at(&mut source, 200_001);
        // Compare missing histories within the same retained projection.
        let mut v4 = old.clone();
        downgrade_clock(&mut v4, version, first_missing, layout);
        source
            .load_file(&v4, &mut source.file_tools(0).unwrap())
            .unwrap();
        // Strip fields introduced after this version.
        downgrade_clock(&mut old, version, first_missing, layout);

        let mut restored = support::machine(board, &rom, 2);
        let mut tools = restored.file_tools(0).unwrap();
        assert_eq!(
            restored.load_file(&old, &mut tools).unwrap().compatibility,
            Compatibility::Migrated
        );
        assert_eq!(restored.cut(), source.cut());
        // After 64 native samples, all missing history has been overwritten.
        let end = Time::md(250_001);
        for md in [&mut restored, &mut source] {
            assert_eq!(
                md.run_until(&mut Play, end, &mut md.slot()),
                RunOutcome::Reached(end)
            );
        }
        assert_eq!(hash(&mut restored), hash(&mut source));
    }
}

#[test]
fn fm_reconstruction_survives_partial_frame_file_and_exact_splits() {
    let rom = constant_dac_rom();
    for pal in [false, true] {
        let board = Board {
            pal,
            ..Board::EARLY_NTSC
        };
        let mut source = support::machine(board, &rom, 1);
        record(&mut source, &mut Play, 200_001, &mut Streams::default());
        let bytes = image(&source);
        let (chunk, _, _) = locate(&bytes, *b"MACH", &[14]);
        let digest = u64::from_be_bytes(bytes[chunk + 11..chunk + 19].try_into().unwrap());
        top_state::file::assert_locked_layout(*b"MACH", 9, digest);
        let mut expected = Streams::default();
        record(&mut source, &mut Play, 2_000_001, &mut expected);
        let mut restored = support::machine(board, &rom, 2);
        let before = hash(&mut restored);
        let mut bad = bytes.clone();
        alter_scalar(&mut bad, *b"MACH", &[14, 7], |slot| {
            slot[0] = (slot[0] + 1) % 24;
        });
        assert!(
            restored
                .load_file(&bad, &mut restored.file_tools(0).unwrap())
                .is_err()
        );
        assert_eq!(hash(&mut restored), before);
        resume(&mut restored, &bytes);
        let mut exact = Inspect::trace(top_core::Silent, TableKind::Exact);
        let mut actual = Streams::default();
        for cut in [200_113, 201_001, 400_003, 2_000_001] {
            record(&mut restored, &mut exact, cut, &mut actual);
        }
        compare_streams(&expected, &actual, "FM reconstruction", 200_001);
        assert_eq!(hash(&mut restored), hash(&mut source));
        // Every retained sample is stationary, including the first after load.
        let levels: Vec<_> = actual
            .audio
            .0
            .chunks_exact(12)
            .map(|frame| i16::from_be_bytes([frame[8], frame[9]]))
            .collect();
        assert!(!levels.is_empty());
        assert!(
            levels.iter().all(|&level| level == 5856),
            "constant DAC: {levels:?}"
        );
    }
}

fn constant_dac_rom() -> Vec<u8> {
    let mut rom = support::header();
    support::write(&mut rom, 0x00a1_1100, 0x100, true);
    support::write(&mut rom, 0x00a1_1200, 0x100, true);
    support::emit(&mut rom, &[0x0839, 0, 0x00a1, 0x1100, 0x66f6]);
    for (port, reg, data) in [(2, 0xb6, 0xc0), (0, 0x2a, 0xff), (0, 0x2b, 0x80)] {
        support::write(&mut rom, 0x00a0_4000 + port, reg, false);
        support::emit(&mut rom, &[0x4e71; 40]);
        support::write(&mut rom, 0x00a0_4001 + port, data, false);
        support::emit(&mut rom, &[0x4e71; 140]);
    }
    support::emit(&mut rom, &[0x60fe]);
    rom
}

#[test]
fn md_reset_mid_frame_keeps_converter_phase_through_file_reload() {
    let rom = constant_dac_rom();
    let board = Board::EARLY_NTSC;
    let mut source = support::machine(board, &rom, 1);
    record(&mut source, &mut Play, 200_001, &mut Streams::default());
    source.submit_reset(Time::md(200_103), true).unwrap();
    source.submit_reset(Time::md(201_003), false).unwrap();
    record(&mut source, &mut Play, 200_500, &mut Streams::default());
    let bytes = image(&source);
    // Reset restarted OPN2, but the converter retains its unfinished frame.
    assert_ne!(
        scalar(&bytes, *b"MACH", &[14, 2]),
        scalar(&bytes, *b"MACH", &[14, 7])
    );
    let mut loaded = support::machine(board, &rom, 2);
    resume(&mut loaded, &bytes);
    let mut expected = Streams::default();
    let mut actual = Streams::default();
    record(&mut source, &mut Play, 300_003, &mut expected);
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    for cut in [200_777, 201_003, 201_004, 202_001, 300_003] {
        record(&mut loaded, &mut exact, cut, &mut actual);
    }
    compare_streams(&expected, &actual, "FM reset phase", 200_500);
    assert_eq!(hash(&mut source), hash(&mut loaded));
}

#[test]
fn v4_md_and_pbc_files_seed_the_current_fm_reconstruction() {
    for pbc in [false, true] {
        let rom = constant_dac_rom();
        let open = |id| {
            if pbc {
                let mut cart = vec![0; 16384];
                cart[..2].copy_from_slice(&[0x18, 0xfe]); // authored Z80 loop
                System::load_pbc(
                    top_core::PbcHost::Md1,
                    false,
                    false,
                    top_core::PbcMedia::cartridge(
                        cart.into_boxed_slice(),
                        top_core::cartridge::sms::Board::LINEAR,
                    ),
                    MdOptions::default(),
                    NonZeroU64::new(id).unwrap(),
                )
                .unwrap()
            } else {
                support::machine(Board::EARLY_NTSC, &rom, id)
            }
        };
        let mut source = open(1);
        let mut old = image_at(&mut source, 200_001);
        let phase = scalar(&old, *b"MACH", &[14, 7])[0];
        assert_ne!(phase, 0);
        downgrade_clock(&mut old, 4, 14, 0x0b83_325f_0889_0696);
        let epoch: u32 = if pbc { 5 } else { 8 };
        old[6..10].copy_from_slice(&epoch.to_be_bytes());
        alter_scalar(&mut old, *b"IDEN", &[], |payload| {
            payload[..4].copy_from_slice(&epoch.to_be_bytes());
        });
        let mut loaded = open(2);
        assert_eq!(
            loaded
                .load_file(&old, &mut loaded.file_tools(0).unwrap())
                .unwrap()
                .compatibility,
            Compatibility::Migrated
        );
        let current = image(&loaded);
        assert_eq!(scalar(&current, *b"MACH", &[14, 1]), [1]);
        assert_eq!(scalar(&current, *b"MACH", &[14, 2]), [phase]);
        assert_eq!(scalar(&current, *b"MACH", &[14, 7]), [phase]);
        let mut replay = open(3);
        resume(&mut replay, &current);
        let mut expected = Streams::default();
        let mut actual = Streams::default();
        record(&mut loaded, &mut Play, 300_003, &mut expected);
        record(
            &mut replay,
            &mut Inspect::trace(Silent, TableKind::Exact),
            300_003,
            &mut actual,
        );
        compare_streams(&expected, &actual, "migrated FM reconstruction", 200_001);
        assert_eq!(hash(&mut loaded), hash(&mut replay));
    }
}

#[test]
fn old_files_retain_raw_or_complete_frame_gain_across_resaves() {
    use top_audio::MdProjection;
    for (version, projection, first_missing, layout) in [
        (4, MdProjection::RawSlots, 14, 0x0b83_325f_0889_0696),
        (5, MdProjection::CompleteFrames, 15, 0xadfa_bd24_bea3_8a22),
    ] {
        let rom = constant_dac_rom();
        for pal in [false, true] {
            let board = Board {
                pal,
                ..Board::EARLY_NTSC
            };
            let mut source = support::machine(board, &rom, 1);
            let mut start = image(&source);
            let reference_hash = hash(&mut source);
            alter_scalar(&mut start, *b"MACH", &[15], |v| v[0] = projection as u8);
            resume(&mut source, &start);
            assert_ne!(hash(&mut source), reference_hash);
            record(&mut source, &mut Play, 200_001, &mut Streams::default());
            let mut old = image(&source);
            // v4 retains the real partial raw pins and stems; v5 retains the
            // complete-frame areas. Neither migration can discard that history.
            downgrade_clock(&mut old, version, first_missing, layout);
            let mut loaded = support::machine(board, &rom, 2);
            assert_ne!(loaded.audio_projection(), source.audio_projection());
            assert_eq!(
                loaded
                    .load_file(&old, &mut loaded.file_tools(0).unwrap())
                    .unwrap()
                    .compatibility,
                Compatibility::Migrated
            );
            assert_eq!(loaded.audio_projection(), projection);
            let resaved = image(&loaded);
            let mut replay = support::machine(board, &rom, 3);
            resume(&mut replay, &resaved);
            assert_eq!(replay.audio_projection(), projection);
            let mut expected = Streams::default();
            let mut actual = Streams::default();
            let mut again = Streams::default();
            record(&mut source, &mut Play, 600_003, &mut expected);
            let mut exact = Inspect::trace(Silent, TableKind::Exact);
            for cut in [200_113, 201_001, 301_003, 600_003] {
                record(&mut loaded, &mut exact, cut, &mut actual);
                record(&mut replay, &mut Play, cut, &mut again);
            }
            compare_streams(&expected, &actual, "old projection continuation", 200_001);
            compare_streams(&actual, &again, "resaved old projection", 200_001);
            if projection == MdProjection::CompleteFrames {
                assert!(
                    actual
                        .audio
                        .0
                        .chunks_exact(12)
                        .all(|frame| i16::from_be_bytes([frame[8], frame[9]]) == 1112)
                );
            }
            // Invalid projection discriminants must refuse atomically.
            let before = hash(&mut replay);
            let mut bad = resaved.clone();
            alter_scalar(&mut bad, *b"MACH", &[15], |v| v[0] = 3);
            assert!(
                replay
                    .load_file(&bad, &mut replay.file_tools(0).unwrap())
                    .is_err()
            );
            assert_eq!(hash(&mut replay), before);
        }
    }
    for pal in [false, true] {
        pbc_prior_epoch_retains_complete_frames(pal);
    }
}

/// Epochs 9 and 11 have the current layout. Epoch 9 precedes the Mode 4 slot
/// schedule and epoch 11 the V increment, line event and frame flag at d=318.
#[test]
fn pbc_epoch_9_and_11_files_load_and_resave_as_the_current_epoch() {
    let open = |id| {
        let mut cart = vec![0; 16384];
        cart[..2].copy_from_slice(&[0x18, 0xfe]); // authored Z80 loop
        System::load_pbc(
            top_core::PbcHost::Md1,
            false,
            false,
            top_core::PbcMedia::cartridge(
                cart.into_boxed_slice(),
                top_core::cartridge::sms::Board::LINEAR,
            ),
            MdOptions::default(),
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };
    let mut source = open(1);
    let current = image_at(&mut source, 200_001);
    assert_eq!(current[6..10], 13_u32.to_be_bytes());
    let with_epoch = |epoch: u32| {
        let mut old = current.clone();
        old[6..10].copy_from_slice(&epoch.to_be_bytes());
        alter_scalar(&mut old, *b"IDEN", &[], |payload| {
            payload[..4].copy_from_slice(&epoch.to_be_bytes());
        });
        old
    };
    let mut loaded = open(2);
    let mut tools = loaded.file_tools(0).unwrap();
    for epoch in [9, 11] {
        loaded.load_file(&with_epoch(epoch), &mut tools).unwrap();
        assert_eq!(hash(&mut loaded), hash(&mut source));
        assert_eq!(image(&loaded)[6..10], 13_u32.to_be_bytes());
    }
    for epoch in [10, 12] {
        assert!(loaded.load_file(&with_epoch(epoch), &mut tools).is_err());
    }
}

fn pbc_prior_epoch_retains_complete_frames(pal: bool) {
    use top_audio::MdProjection;
    // Prior PBC epoch 7 used MACH v5: preserve its complete-frame selection
    // and old PSG gain, including a resave and split Exact continuation.
    let open = |id| {
        let mut cart = vec![0; 16384];
        // Tone 0, period 0, attenuation 0: a settled ultrasonic tone
        // contributes its 500-milli-level mean through the board FIR.
        let program = [
            0x3e, 0x80, 0xd3, 0x7f, 0x3e, 0, 0xd3, 0x7f, 0x3e, 0x90, 0xd3, 0x7f, 0x18, 0xfe,
        ];
        cart[..program.len()].copy_from_slice(&program);
        System::load_pbc(
            top_core::PbcHost::Md1,
            pal,
            false,
            top_core::PbcMedia::cartridge(
                cart.into_boxed_slice(),
                top_core::cartridge::sms::Board::LINEAR,
            ),
            MdOptions::default(),
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };
    let mut source = open(1);
    let mut initial = image(&source);
    alter_scalar(&mut initial, *b"MACH", &[15], |v| {
        v[0] = MdProjection::CompleteFrames as u8;
    });
    resume(&mut source, &initial);
    record(&mut source, &mut Play, 200_001, &mut Streams::default());
    let mut old = image(&source);
    downgrade_clock(&mut old, 5, 15, 0xadfa_bd24_bea3_8a22);
    old[6..10].copy_from_slice(&7_u32.to_be_bytes());
    alter_scalar(&mut old, *b"IDEN", &[], |v| {
        v[..4].copy_from_slice(&7_u32.to_be_bytes());
    });
    let mut loaded = open(2);
    assert_eq!(
        loaded
            .load_file(&old, &mut loaded.file_tools(0).unwrap())
            .unwrap()
            .compatibility,
        Compatibility::Migrated
    );
    assert_eq!(loaded.audio_projection(), MdProjection::CompleteFrames);
    let resaved = image(&loaded);
    let mut replay = open(3);
    resume(&mut replay, &resaved);
    assert_eq!(replay.audio_projection(), MdProjection::CompleteFrames);
    let mut expected = Streams::default();
    let mut actual = Streams::default();
    let mut again = Streams::default();
    record(&mut source, &mut Play, 600_003, &mut expected);
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    for cut in [200_113, 201_001, 301_003, 600_003] {
        record(&mut loaded, &mut exact, cut, &mut actual);
        record(&mut replay, &mut Play, cut, &mut again);
    }
    compare_streams(&expected, &actual, "epoch 7 PBC old PSG gain", 200_001);
    compare_streams(&actual, &again, "resaved epoch 7 PBC", 200_001);
    assert!(!actual.audio.0.is_empty());
    assert!(
        actual
            .audio
            .0
            .chunks_exact(12)
            .all(|f| i16::from_be_bytes([f[8], f[9]]) == 341
                && i16::from_be_bytes([f[10], f[11]]) == 341)
    );
}

#[test]
#[allow(clippy::cast_precision_loss)]
fn authored_fm_psg_pairs_preserve_the_published_relative_gain() {
    // The original MDFourier register fixture is unavailable. Use independent
    // authored FM/PSG patches near its first two pairs to measure the change in
    // each source's AC gain, then apply their quotient to the published ratios.
    let rms = |bytes: &[u8]| {
        let values: Vec<_> = bytes
            .chunks_exact(12)
            .skip(2400)
            .map(|f| f64::from(i16::from_be_bytes([f[8], f[9]])))
            .collect();
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64).sqrt()
    };
    for (high, period, published) in [(0x19, 223_u16, 1.166), (0x21, 111, 1.182)] {
        let mut rom = support::header();
        support::write(&mut rom, 0x00a1_1100, 0x100, true);
        support::write(&mut rom, 0x00a1_1200, 0x100, true);
        support::emit(&mut rom, &[0x0839, 0, 0x00a1, 0x1100, 0x66f6]);
        let mut ym = |reg, data| {
            support::write(&mut rom, 0x00a0_4000, reg, false);
            support::emit(&mut rom, &[0x4e71; 40]);
            support::write(&mut rom, 0x00a0_4001, data, false);
            support::emit(&mut rom, &[0x4e71; 140]);
        };
        for op in [0, 4, 8, 12] {
            for (reg, value) in [
                (0x30, 1),
                (0x40, if op == 0 { 0 } else { 127 }),
                (0x50, 31),
                (0x60, 0),
                (0x70, 0),
                (0x80, 0),
            ] {
                ym(reg + op, value);
            }
        }
        for (reg, data) in [
            (0xb0, 7),
            (0xb4, 0xc0),
            (0xa4, high),
            (0xa0, 0x64),
            (0x28, 0xf0),
        ] {
            ym(reg, data);
        }
        for data in [0x80 | (period & 15), period >> 4, 0x90] {
            support::write(&mut rom, 0x00c0_0011, data, false);
        }
        support::emit(&mut rom, &[0x60fe]);
        let mut levels = [[0.0; 2]; 2];
        for (mode, projection) in [
            top_audio::MdProjection::CompleteFrames,
            top_audio::MdProjection::Reference,
        ]
        .into_iter()
        .enumerate()
        {
            for (source, level) in levels[mode].iter_mut().enumerate() {
                let mut md = support::machine(Board::EARLY_NTSC, &rom, 1);
                let mut start = image(&md);
                alter_scalar(&mut start, *b"MACH", &[15], |v| v[0] = projection as u8);
                resume(&mut md, &start);
                md.set_board_filter(MdBoardFilter::Bypass);
                md.set_audio_mix(top_audio::MdAudioMix {
                    fm_enabled: if source == 0 { 0x7f } else { 0 },
                    psg_enabled: if source == 1 { 15 } else { 0 },
                    ..top_audio::MdAudioMix::VA3
                });
                let mut pcm = Streams::default();
                record(&mut md, &mut Play, 32_215_905, &mut pcm);
                *level = rms(&pcm.audio.0);
            }
        }
        let fm_gain = levels[1][0] / levels[0][0];
        let psg_gain = levels[1][1] / levels[0][1];
        let projected_ratio = published * fm_gain / psg_gain;
        println!(
            "authored pair: published={published}, FM gain={fm_gain:.6}, PSG gain={psg_gain:.6}, projected ratio={projected_ratio:.6}"
        );
        assert!((fm_gain - 79.0 / 15.0).abs() < 0.02);
        assert!((psg_gain - 79.0 / 15.0).abs() < 0.02);
        assert!((projected_ratio / published - 1.0).abs() < 0.01);
    }
}
