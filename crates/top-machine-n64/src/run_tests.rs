// SPDX-License-Identifier: MPL-2.0
//! Runs, saved states and host access.

use alloc::{boxed::Box, vec, vec::Vec};

use top_bus::av::{FieldWriter, PcmBatch, PixelCode, SourceId, SourceLine, SourceSpan, Span};
use top_core::Play;
use top_state::StateHash;

use super::*;
use crate::testing::{ANSWER, COPY, COUNTER, FRAME_BUFFER, ORANGE, Program, SENT, busy, video};
use crate::{Boot, CONNECTOR, Stopped, button};

#[path = "turn_tests.rs"]
mod turns;

const PORT: DevicePath = DevicePath::port(0);
/// Ticks of a run that ends all the work of the busy program.
const RUN: u64 = MILLISECOND * 20;
const MILLISECOND: u64 = 267_750_000;
/// Ticks of a field of 263 lines.
const FIELD: i64 = 263 * 3094 * 5_500;

/// Everything a run gives.
#[derive(Debug, Default, Eq, PartialEq)]
struct Log {
    frames: Vec<(u64, [i16; 2])>,
    /// Line, line origin, start, period and codes.
    spans: Vec<(u16, u64, u64, u64, Vec<PixelCode>)>,
}

impl FrameSink for Log {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("every span has a line origin")
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        let Span {
            raster,
            start,
            period,
        } = span;
        self.spans
            .push((raster, origin, start, period, codes.to_vec()));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.frames
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

fn system(program: &Program) -> System<N64> {
    let mut system = N64::start(program.machine(), NonZeroU64::MIN).unwrap();
    system.n64_set_controller(PORT, true).unwrap();
    system
        .n64_set_controls(PORT, button::A, [0x20, -0x10])
        .unwrap();
    system
}

fn run_with(system: &mut System<N64>, tick: u64, output: &mut impl FrameSink) {
    let mut recovery = system.slot();
    let at = Time::n64(tick);
    assert_eq!(
        system.run_n64_with_output(&mut Play, at, &mut recovery, output),
        RunOutcome::Reached(at)
    );
}

fn run_to(system: &mut System<N64>, tick: u64) -> Log {
    let mut log = Log::default();
    run_with(system, tick, &mut log);
    log
}

fn hash(system: &mut System<N64>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

#[test]
fn every_unit_does_its_work() {
    let program = busy();
    let mut system = system(&program);
    let log = run_to(&mut system, RUN);
    let machine = system.machine();
    assert_eq!(machine.stop(), None);
    let board = machine.board();
    let ram = |address: u32, length| &board.ram.bytes()[address as usize..][..length];

    // The transfer from the cartridge.
    let cartridge = program.cartridge();
    assert_eq!(ram(COPY, 0x800), &cartridge[0x1000..0x1800]);
    // The rectangle.
    let last = FRAME_BUFFER + 4 * (320 * 240 - 1);
    assert_eq!(ram(FRAME_BUFFER, 4), ORANGE.to_be_bytes());
    assert_eq!(ram(last, 4), ORANGE.to_be_bytes());
    assert_eq!(board.display.interface.status & 0x368, 0);
    assert!(board.mi.pending(top_n64::mi::Source::Dp));
    // The controller.
    assert_eq!(
        ram(ANSWER, 8),
        [0xff, 0x01, 0x04, 0x01, 0x80, 0x00, 0x20, 0xf0]
    );
    // The signal processor counts, and its transfer is over.
    let counter = &board.signal.data[COUNTER..COUNTER + 4];
    assert!(u32::from_be_bytes([counter[0], counter[1], counter[2], counter[3]]) > 100_000);
    assert_eq!(board.signal.interface.status, 0);

    // The sound: 32 samples of 22.7 microseconds are 34 frames.
    assert_eq!(log.frames.len(), 48 * 20);
    assert!(log.frames.iter().zip(0..).all(|(frame, n)| frame.0 == n));
    let full = |frame: &[i16; 2]| *frame == [0x4000, -0x4000];
    let heard = log.frames.iter().filter(|(_, frame)| full(frame)).count();
    assert!((30..=35).contains(&heard), "{heard}");
    assert_eq!(log.frames.last().unwrap().1, [0; 2]);

    // The picture shows the rectangle.
    let orange = PixelCode::rgb888(SourceId::N64Vi, Some([0xff, 0x80, 0]));
    assert!(log.spans.iter().any(|span| span.4.contains(&orange)));
}

/// Without a receiver the run does the same.
#[test]
fn a_silent_run_is_the_same_run() {
    let program = busy();
    let end = 3 * MILLISECOND;
    let mut heard = system(&program);
    run_to(&mut heard, end);
    let mut silent = system(&program);
    let mut recovery = silent.slot();
    let at = Time::n64(end);
    assert_eq!(
        silent.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    assert_eq!(hash(&mut silent), hash(&mut heard));
}

/// Saves at a cut, by slot and by file, then compares both continuations with
/// the run that never stopped.
#[test]
fn a_restored_run_is_the_same_run() {
    let program = busy();
    let end = 2 * MILLISECOND;
    let mut whole = system(&program);
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    // On a clock of the processor, beside it, and inside each kind of work.
    for cut in [1, 2_856, 2_857, 500_001, 50_000_000, 150_000_123, end - 1] {
        let mut system = system(&program);
        run_to(&mut system, cut);
        let at_cut = hash(&mut system);
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let mut scratch = system.state_scratch();
        let (bytes, entries) = system.n64_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = system.n64_save_file(&mut file, &mut scratch).unwrap();
        let rest = run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "stopped at {cut}");

        system.load(&mut slot).unwrap();
        assert_eq!(hash(&mut system), at_cut);
        assert_eq!(run_to(&mut system, end), rest);
        assert_eq!(hash(&mut system), expected, "slot at {cut}");

        let mut fresh = super::tests::system(&program);
        fresh
            .n64_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(fresh.cut(), Time::n64(cut));
        assert_eq!(run_to(&mut fresh, end), rest);
        assert_eq!(hash(&mut fresh), expected, "file at {cut}");
    }
}

#[test]
fn a_file_keeps_the_wait_for_a_fetch_or_a_dirty_eviction() {
    use top_n64::ram::Ram;

    // SW t1, 0(t0) ends an instruction line. LW t2, 0x2000(t0) starts
    // another and displaces the dirty data line from the same cache slot.
    let start = || {
        let mut machine = Program::default().machine();
        let cached = 0xffff_ffff_8000_0000;
        machine.cpu.registers.pc = cached + 0x1c;
        machine.cpu.registers.set(8, cached + 0x1000);
        machine.cpu.registers.set(9, 7);
        let ram = &mut machine.board.ram;
        ram.write(0x1c, &0xad09_0000_u32.to_be_bytes());
        ram.write(0x20, &0x8d0a_2000_u32.to_be_bytes());
        ram.write(0x3000, &9_u32.to_be_bytes());
        N64::start(machine, NonZeroU64::MIN).unwrap()
    };
    let mut whole = start();
    let clock = whole.machine().time().cpu_clock();
    // Store 48 + 41, then fetch 48, write-back 40, fill 40 and two
    // clocks for the load after a store. The target is exclusive.
    let end = 219 * clock;
    run_to(&mut whole, end);
    let cpu = whole.machine().cpu();
    assert_eq!(cpu.registers.get(10), 9);
    assert_eq!((cpu.cp0.count, cpu.cp0.count_phase), (109, true));
    let expected = hash(&mut whole);

    for (cut, due) in [(100, 137), (150, 177)] {
        let mut split = start();
        run_to(&mut split, cut * clock + 1);
        assert!(!split.machine().cpu().between_instructions());
        assert_eq!(split.machine().schedule.get(Unit::Processor), due * clock);
        let mut scratch = split.state_scratch();
        let (bytes, entries) = split.n64_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; bytes];
        let length = split.n64_save_file(&mut file, &mut scratch).unwrap();
        let mut fresh = start();
        fresh
            .n64_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        run_to(&mut fresh, end);
        assert_eq!(hash(&mut fresh), expected, "restored at clock {cut}");
    }
}

#[test]
fn rsp_multiply_files_and_output_match_across_both_paths() {
    let program = crate::testing::busy_with_signal(&[
        0x3401_4000, // ORI r1, r0, 0x4000
        0x4881_0800, // MTC2 r1, v1[0]
        0x4b01_0880, // VMULF v2, v1, v1[0]
        0x4b01_08c8, // VMACF v3, v1, v1[0]
        0x4802_1800, // MFC2 r2, v3[0]
        0xac02_0000, // SW r2, 0(r0)
        0x0800_0002, // J 8
        0,
    ]);
    let paths = FastPaths {
        rsp_multiplies: true,
        ..FastPaths::default()
    };
    compare_paths(&program, paths, |machine| {
        assert_eq!(&machine.board.signal.data[..4], &[0, 0, 0x40, 0]);
    });
}

#[test]
fn decoded_blocks_match_files_and_output_with_and_without_turns() {
    let mut program = Program::default();
    video(&mut program);
    // An eight-word loop in cached RDRAM. Load-use and store interlocks,
    // a multiply and a useful delay slot keep it out of the idle path.
    let words = [
        0x8c43_0000, // LW r3, 0(r2)
        0x2463_0001, // ADDIU r3, r3, 1
        0xac43_0000, // SW r3, 0(r2)
        0x8c44_0000, // LW r4, 0(r2)
        0x0064_0019, // MULTU r3, r4
        0x0000_2812, // MFLO r5
        0x1000_fff9, // BEQ r0, r0, to the load
        0x24c6_0001, // ADDIU r6, r6, 1
    ];
    for (address, word) in (0x1000..).step_by(4).zip(words) {
        program.store(address, word);
    }
    program.store(0x2000, 0);
    program.raw(&[
        0x4008_8000, // MFC0 t0, Config
        0x3508_0003, // ORI t0, t0, 3
        0x4088_8000, // MTC0 t0, Config
        0x3c02_8000, // LUI r2, 0x8000
        0x3449_1000, // ORI t1, r2, 0x1000
        0x3442_2000, // ORI r2, r2, 0x2000
        0x0120_0008, // JR t1
        0x3406_0000, // ORI r6, r0, 0
    ]);
    for processor_turns in [false, true] {
        let paths = FastPaths {
            decoded_blocks: true,
            processor_turns,
            ..FastPaths::default()
        };
        compare_paths(&program, paths, |machine| {
            assert!(machine.cpu.registers.get(6) > 100);
            assert_eq!(machine.cpu.registers.pc & !31, 0xffff_ffff_8000_1000);
        });
    }
}

fn compare_paths(program: &Program, paths: FastPaths, check_cut: impl Fn(&Machine)) {
    let start = |paths| {
        let mut machine = program.machine();
        machine.set_fast_paths(paths);
        N64::start(machine, NonZeroU64::MIN).unwrap()
    };
    let cut = MILLISECOND / 3 + 17;
    let end = 3 * MILLISECOND + 1;
    let mut exact = start(FastPaths::default());
    let mut fast = start(paths);
    assert_eq!(run_to(&mut exact, cut), run_to(&mut fast, cut));
    check_cut(exact.machine());

    let mut scratch = exact.state_scratch();
    let (bound, entries) = exact.n64_file_requirements(&mut scratch).unwrap();
    let mut save = |system: &System<N64>| {
        let mut bytes = vec![0; bound];
        let len = system.n64_save_file(&mut bytes, &mut scratch).unwrap();
        bytes.truncate(len);
        bytes
    };
    let original = save(&exact);
    let candidate = save(&fast);
    assert_eq!(original.len(), candidate.len());
    let mismatch = original.iter().zip(&candidate).position(|(a, b)| a != b);
    assert_eq!(mismatch, None, "first differing byte at the cut");

    let output = run_to(&mut exact, end);
    let expected = hash(&mut exact);
    assert_eq!(run_to(&mut fast, end), output);
    assert_eq!(hash(&mut fast), expected);
    for (paths, image) in [(paths, original), (FastPaths::default(), candidate)] {
        let mut fresh =
            N64::power_on_with_paths(program.launch(), [1; 4], paths, NonZeroU64::MIN).unwrap();
        fresh
            .n64_load_file(&image, &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(fresh.machine().fast_paths(), paths);
        assert_eq!(run_to(&mut fresh, end), output);
        assert_eq!(hash(&mut fresh), expected);
        let reset = N64::power_cycle(&fresh, NonZeroU64::MIN).unwrap();
        assert_eq!(reset.machine().fast_paths(), paths);
    }
}

/// The turns of an idle loop that a run leaves out change nothing: runs that
/// are too short to leave one out come to the same state.
#[test]
fn an_idle_loop_ends_in_the_same_state() {
    let mut program = Program::default();
    program.wait_for_the_timer();
    // From a clock in the loop, over several interrupts.
    let (start, clock, clocks) = (MILLISECOND, 2_856, 3_000);
    let mut whole = system(&program);
    run_to(&mut whole, start);
    let mut cut = system(&program);
    run_to(&mut cut, start);
    let compare = |system: &System<N64>| system.machine().cpu().cp0.compare;
    let before = compare(&whole);
    let mut waits = false;
    for step in 1..=clocks {
        run_to(&mut cut, start + step * clock);
        waits |= cut.machine().cpu().idle_turns() != 0;
    }
    assert!(waits, "the processor never comes to the loop");
    run_to(&mut whole, start + clocks * clock);
    assert!(compare(&whole).wrapping_sub(before) >= 4 * 251);
    assert_eq!(hash(&mut whole), hash(&mut cut));
}

/// Runs a field and checks its form.
fn run_field(system: &mut System<N64>, lines: usize, length: u64) {
    let start = system.cut();
    let target = system.n64_field_candidate().unwrap();
    let line = SourceLine {
        raster: 0,
        origin: 0,
        first_span: 0,
        span_count: 0,
    };
    let span = SourceSpan {
        start: 0,
        period: 0,
        count: 0,
        first: 0,
    };
    let (mut line_buffer, mut spans) = (vec![line; 700], vec![span; 4096]);
    let mut codes = vec![PixelCode(0); 1024 * 700];
    let mut writer = FieldWriter::new(&mut line_buffer, &mut spans, &mut codes);
    run_with(system, target.edge, &mut writer);
    let field = system.n64_finish_field(writer).unwrap();
    assert!(field.info.complete && field.info.aligned);
    assert_eq!(field.source, SourceId::N64Vi);
    assert_eq!(field.lines.len(), lines);
    assert_eq!(
        (field.info.start, field.info.end),
        (start.edge, target.edge)
    );
    assert_eq!(target.edge - start.edge, length);
}

#[test]
fn a_console_without_a_picture_has_fields() {
    let mut program = Program::default();
    program.idle();
    let mut system = system(&program);
    run_field(&mut system, 263, FIELD.unsigned_abs());
    let count = |system: &System<N64>| system.machine().cpu().cp0.count;
    let before = count(&system);
    run_field(&mut system, 263, FIELD.unsigned_abs());
    // The register counts every 5,712 ticks, and a division has 69 clocks.
    let counted = i64::from(count(&system).wrapping_sub(before));
    assert!((counted - FIELD / 5_712).abs() < 70, "{counted}");
    // No field ends in the middle.
    let cut = system.cut().edge + 1;
    run_to(&mut system, cut);
    let writer = FieldWriter::new(&mut [], &mut [], &mut []);
    assert!(system.n64_finish_field(writer).is_none());
}

/// The program waits for an answer that never comes. Fields still end.
#[test]
fn a_stopped_processor_keeps_the_picture() {
    let mut program = Program::default();
    video(&mut program);
    program.read(0x0490_0000);
    program.idle();
    let mut system = system(&program);
    let first = system.n64_field_candidate().unwrap();
    run_to(&mut system, first.edge);
    // The program has changed the length of the field.
    let mut end = system.n64_field_candidate().unwrap();
    while end.edge - system.cut().edge < 200 * 3094 * 5_500 {
        run_to(&mut system, end.edge);
        end = system.n64_field_candidate().unwrap();
    }
    let Some(Stopped::Request(stop)) = system.machine().stop() else {
        panic!("the processor runs");
    };
    assert_eq!(stop.address, 0x0490_0000);
    run_to(&mut system, end.edge);
    run_field(&mut system, 263, FIELD.unsigned_abs());
}

#[test]
fn the_reset_button_starts_the_processor_again() {
    let mut rom = Program::default();
    rom.store(0x0400_0000, 1);
    rom.idle();
    let mut image = rom.bytes();
    image.resize(1984, 0);
    let mut program = Program::default();
    // The end of the boot phase.
    program.store(0x1fc0_07fc, 8);
    program.idle();
    let mut launch = program.launch();
    launch.boot = Boot::Rom(image.into_boxed_slice().try_into().unwrap());
    let mut machine = Machine::new(launch).unwrap();
    // The state after the boot ROM.
    machine.board.pif.power_on_checked(crate::Cic::Nus6102);
    machine.board.signal.data[0x40..][..program.bytes().len()].copy_from_slice(&program.bytes());
    machine.cpu.registers.pc = top_n64::boot::ENTRY;

    let mut system = N64::start(machine, NonZeroU64::MIN).unwrap();
    let started = |system: &System<N64>| system.machine().board().signal.data[3] == 1;
    run_to(&mut system, MILLISECOND);
    assert!(!system.machine().board().pif.reset_warning());
    system.n64_set_reset(true).unwrap();
    assert!(system.machine().board().pif.reset_warning());
    run_to(&mut system, 100 * MILLISECOND);
    system.n64_set_reset(false).unwrap();
    run_to(&mut system, 500 * MILLISECOND);
    assert!(!started(&system));
    run_to(&mut system, 502 * MILLISECOND);
    assert!(started(&system));
}

#[test]
fn the_host_plugs_and_unplugs() {
    let mut program = Program::default();
    program.idle();
    let mut system = system(&program);
    let connector = DevicePath {
        port: 0,
        sockets: [CONNECTOR, 0, 0],
    };
    let contents: Box<[u8; top_joybus::CONTROLLER_PAK_BYTES]> =
        vec![0x5a; top_joybus::CONTROLLER_PAK_BYTES]
            .into_boxed_slice()
            .try_into()
            .unwrap();
    system
        .n64_set_pak(connector, Some(Pak::Memory(&contents[..])))
        .unwrap();
    assert_eq!(system.machine().pak(connector), Some(&contents[..]));
    let with_pak = hash(&mut system);
    system.n64_set_pak(connector, Some(Pak::Rumble)).unwrap();
    assert_eq!(system.machine().pak(connector), None);
    assert_eq!(system.machine().motor(connector), Some(false));
    assert_ne!(hash(&mut system), with_pak);
    // The switch takes nothing out.
    let cycled = N64::power_cycle(&system, NonZeroU64::MIN).unwrap();
    assert_eq!(cycled.cut(), Time::n64(0));
    let machine = cycled.machine();
    assert_eq!(
        machine.identity().fingerprint,
        system.machine().identity().fingerprint
    );
    assert_eq!(machine.motor(connector), Some(false));
    let controller = machine.controller(PORT).unwrap();
    assert_eq!((controller.buttons, controller.stick_x), (button::A, 0x20));
    assert!(controller.pak_present);
    assert!(machine.controller(DevicePath::port(1)).is_none());
    // The pak goes with the controller.
    system.n64_set_controller(PORT, false).unwrap();
    assert_eq!(system.n64_set_pak(connector, None), Err(HostError::Path));
    let wrong = DevicePath {
        port: 0,
        sockets: [2, 0, 0],
    };
    assert_eq!(
        system.n64_set_controller(DevicePath::port(4), true),
        Err(HostError::Path)
    );
    assert_eq!(system.n64_set_pak(wrong, None), Err(HostError::Path));

    assert_eq!(system.machine().save_bytes(), [0xff; 512]);
    system.n64_set_save(&[3; 512]).unwrap();
    assert_eq!(system.machine().save_bytes(), [3; 512]);
    let cycled = N64::power_cycle(&system, NonZeroU64::MIN).unwrap();
    assert_eq!(cycled.machine().save_bytes(), [3; 512]);
    assert_eq!(system.n64_set_save(&[3; 511]), Err(HostError::Size));
    assert!(system.machine().has_reset_button());
}

/// Project-authored cartridge boot code that records `s5` (reset type) at
/// `0x30c`, increments a preserved counter at `0x31c`, records `ErrorEPC` at
/// `0x320`, overwrites a word at the end of the boot-code window in DMEM on
/// cold start only, terminates the boot phase, and idles.
fn reset_probe_program() -> Program {
    let mut program = Program::default();
    program.raw(&[
        0x3c09_a000, // lui   t1, 0xa000
        0xad35_030c, // sw    s5, 0x030c(t1)
        0x16a0_0002, // bne   s5, zero, +2 (keep counter on warm start)
        0x0000_0000, // nop
        0xad20_031c, // sw    zero, 0x031c(t1)
        0x8d28_031c, // lw    t0, 0x031c(t1)
        0x2508_0001, // addiu t0, t0, 1
        0xad28_031c, // sw    t0, 0x031c(t1)
        0x4008_f000, // mfc0  t0, ErrorEPC
        0xad28_0320, // sw    t0, 0x0320(t1)
        0x16a0_0006, // bne   s5, zero, +6 (skip DMEM overwrite on warm start)
        0x0000_0000, // nop
    ]);
    // Overwrite a word inside the boot code window of DMEM (past this program).
    program.store(0x0400_0ff0, 0xdead_beef);
    // End the boot phase so the reset button is enabled.
    program.store(0x1fc0_07fc, 8);
    program.idle();
    program
}

/// Reads the reset type (`s5`) after a cold start and after a reset, on both
/// boot paths (direct boot and a project-authored boot ROM).
#[test]
fn reset_type_after_cold_start_and_reset_on_both_boot_paths() {
    let ram_word = |system: &System<N64>, address: usize| {
        let bytes = &system.machine().board().ram.bytes()[address..address + 4];
        u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    };
    let program = reset_probe_program();

    // 1. Direct boot path.
    let mut direct = system(&program);
    run_to(&mut direct, MILLISECOND);
    assert_eq!(ram_word(&direct, 0x30c), 0);
    assert_eq!(ram_word(&direct, 0x31c), 1);
    assert_eq!(
        &direct.machine().board().signal.data[0xff0..0xff4],
        &0xdead_beef_u32.to_be_bytes()
    );
    assert_eq!(
        direct.machine().board().pif.phase(),
        top_n64::pif::Phase::Running
    );

    direct.n64_set_reset(true).unwrap();
    assert!(direct.machine().board().pif.reset_warning());
    run_to(&mut direct, 100 * MILLISECOND);
    direct.n64_set_reset(false).unwrap();
    run_to(&mut direct, 500 * MILLISECOND);
    assert_eq!(ram_word(&direct, 0x30c), 0);
    run_to(&mut direct, 505 * MILLISECOND);
    assert_eq!(ram_word(&direct, 0x30c), 1);
    assert_eq!(ram_word(&direct, 0x31c), 2);
    assert_ne!(ram_word(&direct, 0x320), 0);
    assert_eq!(&direct.machine().board().signal.data[0xff0..0xff4], &[0; 4]);
    assert_eq!(direct.machine().stop(), None);

    // Second consecutive warm reset.
    direct.n64_set_reset(true).unwrap();
    direct.n64_set_reset(false).unwrap();
    run_to(&mut direct, 1_010 * MILLISECOND);
    assert_eq!(ram_word(&direct, 0x30c), 1);
    assert_eq!(ram_word(&direct, 0x31c), 3);

    // 2. Full boot path with a project-authored boot ROM.
    let mut rom = Program::default();
    rom.raw(&[
        0x3c08_bfc0, // lui  t0, 0xbfc0
        0x8d09_07e4, // lw   t1, 0x07e4(t0)
        0x0009_ac42, // srl  s5, t1, 17
        0x32b5_0001, // andi s5, s5, 1
        0x3c0a_a400, // lui  t2, 0xa400
        0x354a_1000, // ori  t2, t2, 0x1000
        0x0140_0008, // jr   t2
        0x0000_0000, // nop
    ]);
    let mut image = rom.bytes();
    image.resize(1984, 0);
    // IMEM handshake executed by our boot ROM after locking the ROM out.
    let handshake: [u32; 25] = [
        0x3409_0010, // ori  t1, zero, 0x10  (ROM_LOCKOUT)
        0xad09_07fc, // sw   t1, 0x07fc(t0)
        0x8d0a_07fc, // lw   t2, 0x07fc(t0)  (finish SI write)
        0x3409_a536, // ori  t1, zero, 0xa536
        0xad09_07f0, // sw   t1, 0x07f0(t0)
        0x8d0a_07fc, // lw   t2, 0x07fc(t0)
        0x3c09_c0f1, // lui  t1, 0xc0f1
        0x3529_d859, // ori  t1, t1, 0xd859
        0xad09_07f4, // sw   t1, 0x07f4(t0)
        0x8d0a_07fc, // lw   t2, 0x07fc(t0)
        0x3409_0020, // ori  t1, zero, 0x20  (ACQUIRE_CHECKSUM)
        0xad09_07fc, // sw   t1, 0x07fc(t0)
        0x8d0a_07fc, // lw   t2, 0x07fc(t0)
        0x314a_0080, // andi t2, t2, 0x80
        0x1140_fffd, // beq  t2, zero, -3
        0x0000_0000, // nop
        0x3409_0040, // ori  t1, zero, 0x40  (RUN_CHECKSUM)
        0xad09_07fc, // sw   t1, 0x07fc(t0)
        0x8d0a_07fc, // lw   t2, 0x07fc(t0)
        0x3c09_3400, // lui  t1, 0x3400
        0x4089_6000, // mtc0 t1, Status
        0x3c0b_a400, // lui  t3, 0xa400
        0x356b_0040, // ori  t3, t3, 0x0040
        0x0160_0008, // jr   t3
        0x0000_0000, // nop
    ];
    let mut launch = program.launch();
    launch.boot = Boot::Rom(image.into_boxed_slice().try_into().unwrap());
    let mut machine = Machine::new(launch).unwrap();
    machine.board.ram.boot();
    machine.board.signal.data[0x40..][..program.bytes().len()].copy_from_slice(&program.bytes());
    let handshake_bytes: Vec<u8> = handshake.iter().flat_map(|w| w.to_be_bytes()).collect();
    machine.board.signal.instructions[..handshake_bytes.len()].copy_from_slice(&handshake_bytes);
    let mut full = N64::start(machine, NonZeroU64::MIN).unwrap();
    run_to(&mut full, MILLISECOND);
    assert_eq!(ram_word(&full, 0x30c), 0);
    assert_eq!(ram_word(&full, 0x31c), 1);

    full.n64_set_reset(true).unwrap();
    assert!(full.machine().board().pif.reset_warning());
    run_to(&mut full, 100 * MILLISECOND);
    full.n64_set_reset(false).unwrap();
    run_to(&mut full, 505 * MILLISECOND);
    assert_eq!(ram_word(&full, 0x30c), 1);
    assert_eq!(ram_word(&full, 0x31c), 2);
    assert_eq!(full.machine().stop(), None);
}

#[test]
fn direct_boot_reset_times_out_without_terminate() {
    let mut program = Program::default();
    // Terminate only on cold boot (s5 == 0); spin without terminating on warm boot.
    program.raw(&[
        0x16a0_0006, // bne   s5, zero, +6 (to idle)
        0x0000_0000, // nop
    ]);
    program.store(0x1fc0_07fc, 8);
    program.idle();
    let mut sys = system(&program);
    run_to(&mut sys, MILLISECOND);
    assert_eq!(sys.machine().stop(), None);

    sys.n64_set_reset(true).unwrap();
    sys.n64_set_reset(false).unwrap();
    run_to(&mut sys, 505 * MILLISECOND);
    assert_eq!(sys.machine().stop(), None);
    // Five seconds after reset completes, the PIF stops the processor.
    run_to(&mut sys, 5_510 * MILLISECOND);
    assert_eq!(
        sys.machine().stop(),
        Some(Stopped::Pif(top_n64::pif::Failure::BootTimeout))
    );
}

fn si_frame(program: &mut Program, sent: u32, answer: u32, frame: &[u8]) {
    let mut ram = [0u8; 64];
    ram[..frame.len()].copy_from_slice(frame);
    ram[0x3f] = 1;
    for (offset, chunk) in (0u32..).zip(ram.chunks_exact(4)) {
        let word = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        program.store(sent + offset * 4, word);
    }
    program.store(0x0480_0000, sent);
    program.store(0x0480_0010, 0x1fc0_07c0);
    program.wait(0x0480_0018, 3);
    program.store(0x0480_0000, answer);
    program.store(0x0480_0004, 0x1fc0_07c0);
    program.wait(0x0480_0018, 3);
}

#[test]
fn cartridge_clock_reads_sets_and_survives_state_round_trip() {
    use top_time::civil::{Civil, CivilTime};

    let initial = CivilTime::from_civil(&Civil {
        year: 2024,
        month: 2,
        day: 29,
        weekday: 0,
        hour: 12,
        minute: 34,
        second: 56,
    })
    .unwrap();
    let expected_initial = [0x56, 0x34, 0x92, 0x29, 0x04, 0x02, 0x24, 0x01];
    let guest_set = [0x00, 0x00, 0x80, 0x01, 0x03, 0x01, 0x25, 0x01]; // 2025-01-01 00:00:00

    let info_addr = ANSWER;
    let read_addr = ANSWER + 0x40;
    let set_addr = ANSWER + 0x80;
    let mut program = Program::default();
    // 1. Info (0x06) on channel 4.
    si_frame(
        &mut program,
        SENT,
        info_addr,
        &[0, 0, 0, 0, 1, 3, 0x06, 0, 0, 0, 0xfe],
    );
    // 2. Read block 2 (0x07) on channel 4.
    si_frame(
        &mut program,
        SENT + 0x100,
        read_addr,
        &[
            0, 0, 0, 0, 2, 9, 0x07, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xfe,
        ],
    );
    // 3. Stop clock (block 0 byte 1 = 0x04).
    si_frame(
        &mut program,
        SENT + 0x200,
        set_addr,
        &[
            0, 0, 0, 0, 10, 1, 0x08, 0x00, 0x00, 0x04, 0, 0, 0, 0, 0, 0, 0, 0xfe,
        ],
    );
    // 4. Write new time to block 2.
    let mut write_time = [0u8; 18];
    write_time[..8].copy_from_slice(&[0, 0, 0, 0, 10, 1, 0x08, 0x02]);
    write_time[8..16].copy_from_slice(&guest_set);
    write_time[17] = 0xfe;
    si_frame(&mut program, SENT + 0x300, set_addr + 0x40, &write_time);
    // 5. Start clock (block 0 byte 1 = 0x00).
    si_frame(
        &mut program,
        SENT + 0x400,
        set_addr + 0x80,
        &[
            0, 0, 0, 0, 10, 1, 0x08, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xfe,
        ],
    );
    program.idle();

    let make_machine = |clock_start: CivilTime| {
        let mut launch = program.launch();
        launch.clock = true;
        launch.clock_start = clock_start;
        launch.clock_away = None;
        let mut machine = Machine::new(launch).unwrap();
        machine.board.ram.boot();
        machine
    };

    let mut sys = N64::start(make_machine(initial), NonZeroU64::MIN).unwrap();
    run_to(&mut sys, 20 * MILLISECOND);
    let ram = sys.machine().board().ram.bytes();
    assert_eq!(ram[info_addr as usize + 7..][..3], [0x00, 0x10, 0x00]);
    assert_eq!(ram[read_addr as usize + 8..][..8], expected_initial);
    assert_eq!(ram[read_addr as usize + 16], 0x00);
    assert_eq!(ram[set_addr as usize + 16], 0x80);
    assert_eq!(ram[set_addr as usize + 0x40 + 16], 0x80);
    assert_eq!(ram[set_addr as usize + 0x80 + 16], 0x00);

    let clock = sys.machine().cartridge_clock().unwrap();
    assert_eq!(clock.time, guest_set);
    assert_eq!(clock.date_writes(), 1);
    assert!(!clock.stopped());

    // Save state and load into a fresh console started with a different CivilTime.
    let mut scratch = sys.state_scratch();
    let (bytes, entries) = sys.n64_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = sys.n64_save_file(&mut file, &mut scratch).unwrap();

    let mut fresh = N64::start(make_machine(CivilTime::Y2000), NonZeroU64::MIN).unwrap();
    fresh
        .n64_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
        .unwrap();
    let loaded_clock = fresh.machine().cartridge_clock().unwrap();
    assert_eq!(loaded_clock.time, guest_set);
    assert_eq!(loaded_clock.date_writes(), 1);

    // Advance past 1 full second (1000 ms) and confirm the guest clock ticks.
    run_to(&mut fresh, 1_050 * MILLISECOND);
    let after = fresh.machine().cartridge_clock().unwrap();
    assert_eq!(after.time[0], 0x01);
    assert_eq!(after.date_writes(), 1);
}

fn pak_read_frame(address: u16) -> [u8; 39] {
    let mut frame = [0u8; 39];
    let [high, low] = top_joybus::address_word(address).to_be_bytes();
    frame[..5].copy_from_slice(&[3, 33, 0x02, high, low]);
    frame[38] = 0xfe;
    frame
}

fn pak_write_frame(address: u16, value: u8) -> [u8; 39] {
    let mut frame = [0u8; 39];
    let [high, low] = top_joybus::address_word(address).to_be_bytes();
    frame[..5].copy_from_slice(&[35, 1, 0x03, high, low]);
    frame[36] = value;
    frame[38] = 0xfe;
    frame
}

fn pif_frame(frame: &[u8]) -> [u8; 64] {
    let mut ram = [0u8; 64];
    ram[..frame.len()].copy_from_slice(frame);
    ram[0x3f] = 1;
    ram
}

fn si_dma(program: &mut Program, sent: u32, answer: u32) {
    program.store(0x0480_0000, sent);
    program.store(0x0480_0010, 0x1fc0_07c0);
    program.wait(0x0480_0018, 3);
    program.store(0x0480_0000, answer);
    program.store(0x0480_0004, 0x1fc0_07c0);
    program.wait(0x0480_0018, 3);
}

fn synthetic_gb_cart() -> (top_core::gb::cart::GbCart, Vec<u8>) {
    use top_core::gb::cart::{GbCart, GbCartConfig, MapperKind};
    use top_state::MemId;

    // Synthetic 32 KiB Game Boy ROM-only cartridge with no copyrighted logo.
    let mut rom = vec![0u8; 0x8000];
    rom[0x0100..0x0104].copy_from_slice(&[0x00, 0xc3, 0x50, 0x01]);
    for (idx, byte) in rom[0x0104..0x0134].iter_mut().enumerate() {
        *byte = u8::try_from(idx).unwrap_or(0) ^ 0x5a;
    }
    let title = b"TOPEMU TPAK";
    rom[0x0134..0x0134 + title.len()].copy_from_slice(title);
    rom[0x0147] = 0x00; // ROM ONLY
    rom[0x0148] = 0x00; // 32 KiB
    rom[0x0149] = 0x00; // no RAM
    let mut checksum = 0u8;
    for &byte in &rom[0x0134..=0x014c] {
        checksum = checksum.wrapping_sub(byte).wrapping_sub(1);
    }
    rom[0x014d] = checksum;
    let header_copy = rom[0x0100..0x0160].to_vec();
    let config = GbCartConfig {
        mapper: MapperKind::RomOnly,
        rom_banks: 2,
        ram_bytes: 0,
        battery: false,
        cgb_flag: 0,
        header_checksum: checksum,
        menu_at_start: false,
    };
    let cart = GbCart::with_config(
        config,
        rom.into_boxed_slice(),
        None,
        MemId {
            path: [8, 1, 2, 0],
            key: 1,
        },
    )
    .unwrap();
    (cart, header_copy)
}

#[test]
fn transfer_pak_reads_game_boy_header() {
    use crate::POWER_ON;

    let (cart, header_copy) = synthetic_gb_cart();

    // 10 Joybus frames stored in the test cartridge at 0x1000..0x1280.
    let frames = [
        // 0. Info (0x00) on port 0 announces the newly mounted Transfer Pak (0x03).
        pif_frame(&[1, 3, 0x00, 0, 0, 0, 0xfe]),
        // 1. Power on Transfer Pak (0x84 to 0x8000).
        pif_frame(&pak_write_frame(0x8000, POWER_ON)),
        // 2. Read power register (0x8000).
        pif_frame(&pak_read_frame(0x8000)),
        // 3. Enable GB access mode (0x01 to 0xB000).
        pif_frame(&pak_write_frame(0xb000, 0x01)),
        // 4. Read status (0x8D: resetting set).
        pif_frame(&pak_read_frame(0xb000)),
        // 5. Read status again (0x89: resetting cleared).
        pif_frame(&pak_read_frame(0xb000)),
        // 6. Select bank 0 (0x00 to 0xA000).
        pif_frame(&pak_write_frame(0xa000, 0x00)),
        // 7..9. Read Game Boy header across 0xC100, 0xC120, 0xC140 (GB 0x0100..0x015F).
        pif_frame(&pak_read_frame(0xc100)),
        pif_frame(&pak_read_frame(0xc120)),
        pif_frame(&pak_read_frame(0xc140)),
    ];

    let mut program = Program::default();
    let base_sent = SENT;
    let base_answer = 0x6000u32;
    let frame_bytes = u32::try_from(frames.len() * 64).unwrap();
    // Copy all Joybus frames from cartridge 0x1000 into RDRAM in one PI DMA.
    program.store(0x0460_0000, base_sent);
    program.store(0x0460_0004, 0x1000_1000);
    program.store(0x0460_000c, frame_bytes - 1);
    program.wait(0x0460_0010, 3);
    for index in 0..frames.len() {
        let offset = u32::try_from(index * 64).unwrap();
        si_dma(&mut program, base_sent + offset, base_answer + offset);
    }
    program.idle();

    let mut cartridge = program.cartridge();
    for (index, frame) in frames.iter().enumerate() {
        let start = 0x1000 + index * 64;
        cartridge[start..start + 64].copy_from_slice(frame);
    }
    let mut launch = program.launch();
    launch.cartridge = cartridge.into();
    let mut machine = Machine::new(launch).unwrap();
    machine.board.ram.boot();

    let connector = DevicePath {
        port: 0,
        sockets: [CONNECTOR, 0, 0],
    };
    let mut sys = N64::start(machine, NonZeroU64::MIN).unwrap();
    sys.n64_set_controller(PORT, true).unwrap();
    sys.n64_set_transfer_pak(connector, Some(cart)).unwrap();
    assert!(sys.machine().has_transfer_pak(connector));

    run_to(&mut sys, 40 * MILLISECOND);
    let ram = sys.machine().board().ram.bytes();

    // Info reply: controller id 0x0500, status 0x03 (PAK_INSERTED).
    assert_eq!(ram[base_answer as usize + 3..][..3], [0x05, 0x00, 0x03]);
    // Power register reads 0x84.
    let power_read = &ram[base_answer as usize + 0x80 + 5..][..32];
    assert_eq!(power_read, [POWER_ON; 32]);
    assert_eq!(
        ram[base_answer as usize + 0x80 + 37],
        top_joybus::data_crc(power_read)
    );
    // First status read: 0x8D (present | reset_released | resetting | access_mode).
    assert_eq!(&ram[base_answer as usize + 0x100 + 5..][..32], [0x8d; 32]);
    // Second status read: 0x89 (resetting cleared).
    assert_eq!(&ram[base_answer as usize + 0x140 + 5..][..32], [0x89; 32]);
    // Header blocks match the synthetic Game Boy cartridge byte-for-byte with valid CRCs.
    for (block, offset) in [0x1c0usize, 0x200, 0x240].into_iter().zip([0usize, 32, 64]) {
        let data = &ram[base_answer as usize + block + 5..][..32];
        assert_eq!(data, &header_copy[offset..offset + 32]);
        assert_eq!(
            ram[base_answer as usize + block + 37],
            top_joybus::data_crc(data)
        );
    }

    // The cartridge is inspectable while mounted and retrievable on unmount.
    assert!(sys.machine().transfer_pak_cartridge(connector).is_some());
    let removed = sys.n64_take_transfer_pak(connector).unwrap();
    assert!(removed.is_some());
    assert!(!sys.machine().has_transfer_pak(connector));
    assert!(sys.machine().transfer_pak_cartridge(connector).is_none());
}

#[test]
fn restore_rejects_pak_conflict_with_transfer_pak() {
    let mut program = Program::default();
    program.idle();
    let connector = DevicePath {
        port: 0,
        sockets: [CONNECTOR, 0, 0],
    };
    let mut sys = N64::start(program.machine(), NonZeroU64::MIN).unwrap();
    sys.n64_set_controller(PORT, true).unwrap();
    sys.n64_set_pak(connector, Some(Pak::Rumble)).unwrap();

    let mut scratch = sys.state_scratch();
    let (bytes, entries) = sys.n64_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = sys.n64_save_file(&mut file, &mut scratch).unwrap();

    let (cart, _) = synthetic_gb_cart();
    sys.n64_set_transfer_pak(connector, Some(cart)).unwrap();
    assert!(
        sys.n64_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
            .is_err()
    );
    assert!(sys.machine().has_transfer_pak(connector));
}

#[test]
fn transfer_pak_slot_restores_mapper_ram_and_pending_reset() {
    use top_core::gb::cart::GbCart;
    use top_joybus::Request;

    let mut program = Program::default();
    program.idle();
    let mut sys = system(&program);
    let connector = DevicePath {
        port: 0,
        sockets: [CONNECTOR, 0, 0],
    };
    let mut rom = vec![0; 0x8000];
    rom[0x147] = 3; // MBC1 with battery
    rom[0x149] = 2;
    let id = top_state::MemId {
        path: [8, 1, 2, 0],
        key: 1,
    };
    let cart = GbCart::new(rom.into(), None, id).unwrap();
    let mut slot = sys.slot();
    sys.n64_set_transfer_pak(connector, Some(cart)).unwrap();
    sys.access(&owner::KEY)
        .admit(|machine| {
            let mut reply = [0; 63];
            machine.plugs.answer(0, Request::Command(&[0]), &mut reply);
            for (addr, value) in [
                (0x8000, crate::POWER_ON),
                (0xb000, 1),
                (0xc000, 0x0a),
                (0xa000, 2),
                (0xe000, 0x7b),
            ] {
                let frame = pak_write_frame(addr, value);
                machine
                    .plugs
                    .answer(0, Request::Command(&frame[2..37]), &mut reply);
            }
            Ok::<_, HostError>(())
        })
        .unwrap();
    let expected = hash(&mut sys);
    sys.save(&mut slot).unwrap();
    let mut cart = sys.n64_take_transfer_pak(connector).unwrap().unwrap();
    assert_eq!(cart.read_ram(0xa01f, 0xff), 0x7b);
    cart.write_ram(0xa01f, 0);
    cart.write_rom(0, 0);
    sys.n64_set_transfer_pak(connector, Some(cart)).unwrap();
    assert_ne!(hash(&mut sys), expected);
    sys.load(&mut slot).unwrap();
    assert_eq!(hash(&mut sys), expected);
    let cart = sys.machine().transfer_pak_cartridge(connector).unwrap();
    assert_eq!(cart.read_ram(0xa01f, 0xff), 0x7b);
    let pak = sys.machine().plugs.transfers[0].pak.unwrap();
    assert!(pak.powered && pak.access_mode && pak.resetting);
    assert_eq!(pak.bank, 2);
    let cycled = N64::power_cycle(&sys, NonZeroU64::MIN).unwrap();
    assert_eq!(
        cycled.machine().plugs.transfers[0].pak,
        Some(crate::TransferPak::new())
    );
    let cart = cycled.machine().transfer_pak_cartridge(connector).unwrap();
    assert_eq!(cart.read_ram(0xa01f, 0xff), 0xff);
    assert_eq!(cart.ram_bytes()[31], 0x7b);
    let (other, _) = synthetic_gb_cart();
    sys.n64_set_transfer_pak(connector, Some(other)).unwrap();
    let changed = hash(&mut sys);
    assert!(sys.load(&mut slot).is_err());
    assert_eq!(hash(&mut sys), changed);
}

#[test]
fn empty_transfer_pak_survives_power_and_restore() {
    let mut program = Program::default();
    program.idle();
    let mut sys = system(&program);
    let connector = DevicePath {
        port: 0,
        sockets: [CONNECTOR, 0, 0],
    };
    sys.n64_set_transfer_pak(connector, None).unwrap();
    let mut cycled = N64::power_cycle(&sys, NonZeroU64::MIN).unwrap();
    assert!(cycled.machine().has_transfer_pak(connector));
    let mut slot = cycled.slot();
    cycled.save(&mut slot).unwrap();
    cycled.n64_set_pak(connector, None).unwrap();
    cycled.load(&mut slot).unwrap();
    assert!(cycled.machine().has_transfer_pak(connector));
    assert!(cycled.machine().transfer_pak_cartridge(connector).is_none());
}
