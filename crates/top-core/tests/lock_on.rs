// SPDX-License-Identifier: MPL-2.0
//! The lock-on unit and the cartridge on top as two units of one machine
//! (`crates/top-cart/src/lock_on.rs`).
use std::{env, num::NonZeroU64};

use top_core::{
    Board, Compatibility, DiagnosticEvent, DiagnosticMachine, Md, MdOptions, Play, PortId,
    RunOutcome, System, Time,
    av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span},
    buttons,
    cartridge::{Format, Image, LockOnMedia, Mapper},
    cartridge_ticks_per_ms,
};
use top_state::xxh64;

const BASE: usize = 0x20_0000;
const PATCH: usize = 0x4_0000;
const END: Time = Time::md(80_000);

fn emit(rom: &mut Vec<u8>, words: &[u16]) {
    rom.extend(words.iter().flat_map(|word| word.to_be_bytes()));
}

/// Reads each window with D0 clear and set, then writes the upper save.
fn base() -> Vec<u8> {
    let mut rom = vec![0; 0x200];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    // MOVE.W (xxx).L,($FFnnnn).L
    emit(&mut rom, &[0x33f9, 0x0020, 0, 0x00ff, 0]);
    emit(&mut rom, &[0x33f9, 0x0030, 0, 0x00ff, 2]);
    // MOVE.B #1,$A130F1
    emit(&mut rom, &[0x13fc, 1, 0x00a1, 0x30f1]);
    emit(&mut rom, &[0x33f9, 0x0030, 0, 0x00ff, 4]);
    emit(&mut rom, &[0x33f9, 0x0028, 0, 0x00ff, 6]);
    // MOVE.B #$5A,$200001
    emit(&mut rom, &[0x13fc, 0x5a, 0x0020, 1]);
    // STOP
    emit(&mut rom, &[0x4e72, 0x2700]);
    rom.resize(BASE, 0);
    rom
}

/// 2 MiB with odd-lane battery RAM declared in its own header.
fn top() -> Image {
    let mut rom = vec![0; 0x20_0000];
    rom[..2].copy_from_slice(&[0x11, 0x11]);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1b0..0x1bc]
        .copy_from_slice(&[b'R', b'A', 0xf8, 0x20, 0, 0x20, 0, 1, 0, 0x20, 0x3f, 0xff]);
    rom[0x8_0000..0x8_0002].copy_from_slice(&[0x44, 0x44]);
    rom[0x10_0000..0x10_0002].copy_from_slice(&[0x22, 0x22]);
    raw(&rom)
}

fn raw(bytes: &[u8]) -> Image {
    Image::load(bytes, Format::Raw).unwrap()
}

fn machine(patch: bool, top: Option<Image>, id: u64) -> System<Md> {
    let patch = patch.then(|| raw(&vec![0x33; PATCH]));
    System::load_lock_on(
        Board::EARLY_NTSC,
        LockOnMedia::new(raw(&base()), patch).unwrap(),
        top,
        Box::new([]),
        MdOptions::default(),
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap()
}

fn run(md: &mut System<Md>) {
    assert_eq!(
        md.run_until(&mut Play, END, &mut md.slot()),
        RunOutcome::Reached(END)
    );
}

fn file(md: &System<Md>) -> Vec<u8> {
    let mut tools = md.file_tools(0).unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let used = md.save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(used);
    bytes
}

#[test]
fn both_units_answer_in_their_own_windows_and_share_the_latch() {
    let mut md = machine(true, Some(top()), 1);
    run(&mut md);
    assert_eq!(
        &md.work_ram()[..8],
        &[0x11, 0x11, 0x22, 0x22, 0x33, 0x33, 0x44, 0x44]
    );
    assert_eq!(md.xband_game_save().unwrap()[0], 0x5a);
    assert!(!md.is_xband_pair());

    // Nothing falls through to the upper cartridge or to a missing chip.
    let mut bare = machine(false, None, 2);
    run(&mut bare);
    assert_ne!(&bare.work_ram()[..2], &[0x11, 0x11]);
    assert_eq!(bare.xband_game_save(), None);
    let mut unpatched = machine(false, Some(top()), 3);
    run(&mut unpatched);
    let seen = &unpatched.work_ram()[..8];
    assert_eq!(&seen[..4], &[0x11, 0x11, 0x22, 0x22]);
    assert_ne!(&seen[4..6], &[0x22, 0x22]);
    assert_eq!(&seen[6..], &[0x44, 0x44]);
}

#[test]
fn chips_and_upper_cartridge_are_part_of_the_file_identity() {
    let mut md = machine(true, Some(top()), 1);
    run(&mut md);
    let bytes = file(&md);
    let mut same = machine(true, Some(top()), 2);
    let mut tools = same.file_tools(0).unwrap();
    let report = same.load_file(&bytes, &mut tools).unwrap();
    assert_eq!(report.compatibility, Compatibility::Exact);
    assert_eq!(same.xband_game_save(), md.xband_game_save());
    assert_eq!(file(&same), bytes);

    for (patch, upper, id) in [
        (false, Some(top()), 3),
        (true, None, 4),
        (true, Some(raw(&[0; 0x400])), 5),
    ] {
        let mut other = machine(patch, upper, id);
        let mut tools = other.file_tools(0).unwrap();
        assert!(other.load_file(&bytes, &mut tools).is_err());
    }
}

#[test]
fn the_missing_chip_is_reported_once_by_its_hash() {
    // SHA-1 of the patch chip in `docs/specs/md/board-profiles.csv`.
    let sha1 = [
        0x70, 0x42, 0x9f, 0x1d, 0x80, 0x50, 0x3a, 0x06, 0x32, 0xf6, 0x03, 0xbf, 0x76, 0x2f, 0xe0,
        0xbb, 0xaa, 0x88, 0x1d, 0x22,
    ];
    let reports = |md: &mut System<Md>| {
        let mut count = 0;
        md.drain_diagnostics(&mut |event| {
            count += usize::from(event == DiagnosticEvent::MissingRom { sha1 });
        });
        count
    };
    for (patch, expected) in [(false, 1), (true, 0)] {
        let mut md = machine(patch, None, 1);
        md.set_diagnostics(true);
        assert_eq!(reports(&mut md), expected);
        assert_eq!(reports(&mut md), 0);
    }
}

#[derive(Default)]
struct Picture {
    digest: u64,
    bytes: Vec<u8>,
}

impl FrameSink for Picture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.bytes.clear();
        self.bytes.extend(span.raster.to_be_bytes());
        self.bytes.extend(span.start.to_be_bytes());
        self.bytes.extend(span.period.to_be_bytes());
        self.bytes
            .extend(codes.iter().flat_map(|code| code.0.to_be_bytes()));
        self.digest = xxh64(self.digest, &self.bytes);
    }
}

struct NoSound;

impl AudioSink for NoSound {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

/// Running digest after each second, with START pressed on the way.
fn pictures(mut md: System<Md>) -> Vec<u64> {
    const SECONDS: u64 = 20;
    let second = u64::from(cartridge_ticks_per_ms(false)) * 1000;
    for at in [6, 9, 12] {
        for (edge, pad) in [(at * second, buttons::START), (at * second + second / 5, 0)] {
            md.submit_input(Time::md(edge), PortId::One, top_core::InputEvent::Pad(pad))
                .unwrap();
        }
    }
    let mut picture = Picture::default();
    (1..=SECONDS)
        .map(|n| {
            let end = Time::md(n * second);
            let mut slot = md.slot();
            assert_eq!(
                md.run_with_sinks(&mut Play, end, &mut slot, &mut picture, &mut NoSound),
                RunOutcome::Reached(end)
            );
            picture.digest
        })
        .collect()
}

/// A combined dump boots today as one plain cartridge. Its two units must
/// give the same picture for 20 seconds, about 1200 fields.
#[test]
fn a_combined_dump_and_its_two_units_give_the_same_picture() {
    let Some(path) = env::var_os("TOP_LOCK_ON_DUMP") else {
        eprintln!("skipped: supply a private combined dump with TOP_LOCK_ON_DUMP");
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    let image = Image::load(&bytes, Format::Auto).unwrap();
    let (unit, top) = LockOnMedia::split(&image).expect("a combined dump with the known base chip");
    let fused = System::load_image(
        Board::EARLY_NTSC,
        &bytes,
        Format::Auto,
        Box::new([]),
        &[],
        MdOptions::default(),
        NonZeroU64::MIN,
    )
    .expect("the combined dump boots as one cartridge");
    let split = System::load_lock_on(
        Board::EARLY_NTSC,
        unit,
        Some(top),
        Box::new([]),
        MdOptions::default(),
        NonZeroU64::new(2).unwrap(),
    )
    .unwrap();
    assert!(!matches!(
        fused.cartridge_board().unwrap().mapper,
        Mapper::LockOnUnit { .. }
    ));
    let (fused, split) = (pictures(fused), pictures(split));
    println!("one cartridge {fused:016x?}\ntwo units     {split:016x?}");
    assert_eq!(fused, split);
}
