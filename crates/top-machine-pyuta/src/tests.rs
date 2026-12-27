// SPDX-License-Identifier: MPL-2.0
//! Authored big-endian programs. Firmware metadata is a fixture supplied
//! at the content boundary. No retail image or file name is involved.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_audio::grid_tick;
use top_bus::{
    Apply, CycleKind, Event, Observer, ProbeEvent, RecordPhase,
    av::{
        FieldWriter, FrameSink, PcmBatch, PixelCode, Retain, SourceId, SourceLine, SourceSpan, Span,
    },
};
use top_core::{
    Flow, Inspect, Play, Rewind, RuleMatch, RunOutcome, System, TableKind, run::StopWorkspace,
};
use top_state::{StateHash, Stateful, file::Directory};
use top_time::Time;
use top_vdp::ti::{ACTIVE_LINES, PICTURE_DOTS};

use super::*;

pub(super) fn boot(words: &[u16], cartridge: Option<Cartridge>) -> System<Pyuta> {
    let mut image = vec![0; FIRMWARE_LEN];
    image[..4].copy_from_slice(&[0xf0, 0, 2, 0]);
    for (bytes, word) in image[512..].chunks_exact_mut(2).zip(words) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = Firmware::resolve(Some((image.into(), FIRMWARE_SHA1))).unwrap();
    Pyuta::power_on(firmware, cartridge, NonZeroU64::MIN).unwrap()
}

fn run(system: &mut System<Pyuta>, edge: u64) {
    let target = Time::md(edge);
    assert_eq!(
        system.run_until(&mut Play, target, &mut system.slot()),
        RunOutcome::Reached(target)
    );
}

fn capture(system: &mut System<Pyuta>, edge: u64, sink: &mut impl FrameSink) {
    let target = Time::md(edge);
    assert_eq!(
        system.run_pyuta_with_output(&mut Play, target, &mut system.slot(), sink),
        RunOutcome::Reached(target)
    );
}

fn hash(system: &mut System<Pyuta>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn word(system: &System<Pyuta>, address: u16) -> u16 {
    system.machine().cpu().peek(address, Width::Word).unwrap()
}

fn save(system: &System<Pyuta>) -> (Vec<u8>, Directory) {
    let mut scratch = system.state_scratch();
    let (size, count) = system.pyuta_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let len = system.pyuta_save_file(&mut bytes, &mut scratch).unwrap();
    bytes.truncate(len);
    (bytes, Directory::new(count))
}

fn round_trip(system: &mut System<Pyuta>, words: &[u16]) {
    let (file, mut directory) = save(system);
    let at = system.cut();
    let before = hash(system);
    let mut copy = boot(words, None);
    copy.pyuta_load_file(&file, &mut copy.state_scratch(), &mut directory)
        .unwrap();
    assert_eq!(copy.cut(), at);
    assert_eq!(hash(&mut copy), before);
    assert_eq!(copy.machine().cpu(), system.machine().cpu());
    let mut a = Output::default();
    let mut b = Output::default();
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    capture(system, at.edge + 25_000, &mut a);
    capture(&mut copy, at.edge + 25_000, &mut b);
    assert_eq!(a, b);
    assert_eq!(hash(&mut copy), hash(system));
    system.load(&mut slot).unwrap();
    assert_eq!(hash(system), before);
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Output {
    pixels: Vec<(u64, PixelCode)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl FrameSink for Output {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        assert_eq!(span.period, DOT_TICKS);
        for (i, &code) in (0_u64..).zip(codes) {
            self.pixels.push((span.start + i * DOT_TICKS, code));
        }
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.pcm
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

impl Retain for Output {
    type Mark = (usize, usize);

    fn mark(&self) -> Self::Mark {
        (self.pixels.len(), self.pcm.len())
    }

    fn resume(&mut self, (pixels, pcm): Self::Mark) {
        self.pixels.truncate(pixels);
        self.pcm.truncate(pcm);
    }
}

enum BreakAt {
    Entry,
    ExtensionRead,
}

impl Observer for BreakAt {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}
    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if matches!(
            (self, event),
            (Self::Entry, ProbeEvent::Insn { pc: 0x0200, .. })
                | (
                    Self::ExtensionRead,
                    ProbeEvent::AfterWithStatus { addr: 0x0202, .. }
                )
        ) {
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }])
        } else {
            Flow::Continue
        }
    }
}

impl Rewind for BreakAt {
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

fn compare_stop(point: BreakAt, start: u64, expected_cut: u64) {
    let words = program();
    let mut system = boot(&words, None);
    let mut reference = boot(&words, None);
    let mut output = Output::default();
    let mut expected = Output::default();
    let press = (Time::md(19 * CPU_TICKS), Contact::Panel(Key::Enter), true);
    system.pyuta_push_inputs(&[press]).unwrap();
    reference.pyuta_push_inputs(&[press]).unwrap();
    capture(&mut system, start, &mut output);
    let mut inspect = Inspect::trace(point, TableKind::Exact);
    inspect.stopping = true;
    let mut recovery = system.slot();
    let mut equality = system.slot();
    let mut run_to_end =
        |system: &mut System<Pyuta>, inspect: &mut Inspect<BreakAt>, output: &mut Output| {
            system.run_pyuta_stoppable(
                inspect,
                Time::md(50_000),
                StopWorkspace {
                    recovery: &mut recovery,
                    equality: &mut equality,
                    receipts: None,
                },
                output,
            )
        };
    let RunOutcome::Stopped { cut, stops } = run_to_end(&mut system, &mut inspect, &mut output)
    else {
        panic!("missing stop");
    };
    assert_eq!(cut, Time::md(expected_cut));
    assert_eq!(system.cut(), cut);
    assert_eq!(stops.len(), 1);
    let m = system.machine();
    Machine::validate_cut(&m.scalars(), m.config(), cut).unwrap();
    capture(&mut reference, cut.edge, &mut expected);
    assert_eq!(output, expected);
    assert_eq!(hash(&mut system), hash(&mut reference));

    inspect.resume.replace(&stops);
    assert_eq!(
        run_to_end(&mut system, &mut inspect, &mut output),
        RunOutcome::Reached(Time::md(50_000))
    );
    capture(&mut reference, 50_000, &mut expected);
    assert_eq!(output, expected);
    assert_eq!(hash(&mut system), hash(&mut reference));
}

#[test]
fn breakpoint_replays_only_the_exclusive_prefix_and_resumes_without_duplicate_output() {
    // The first LI starts and reads its extension high byte on the same
    // clock as the contact change. Only the post-read cut retains the press.
    let at = 19 * CPU_TICKS;
    compare_stop(BreakAt::Entry, 0, at);
    compare_stop(BreakAt::Entry, at, at);
    compare_stop(BreakAt::ExtensionRead, 0, at + 1);
}

#[test]
fn reset_pair_and_opcode_fetched_high_byte_first_with_exclusive_cuts() {
    let mut machine = boot(&[0x0201, 0x1234, 0x0340], None);
    assert_eq!(machine.machine().cpu().prefetched(), None);
    assert_eq!(machine.machine().transaction().phase(), RecordPhase::Idle);
    for (clock, address) in [(2, 0), (3, 1), (4, 2), (5, 3), (17, 512), (18, 513)] {
        let at = clock * CPU_TICKS;
        run(&mut machine, at);
        let receipt = machine.machine().transaction();
        assert_eq!(receipt.req().addr, address);
        assert_eq!(receipt.pending_effect(), Some(at));
        assert_eq!(receipt.timing().grant, at - CPU_TICKS);
        assert_eq!(receipt.req().kind == CycleKind::Fetch, clock >= 17);
        if clock == 3 || clock == 18 {
            round_trip(&mut machine, &[0x0201, 0x1234, 0x0340]);
        }
    }
    run(&mut machine, 18 * CPU_TICKS + 1);
    let cpu = machine.machine().cpu();
    assert_eq!((cpu.registers().wp, cpu.registers().pc), (0xf000, 512));
    assert_eq!(cpu.prefetched(), Some(0x0201));
    run(&mut machine, 5000);
    assert_eq!(word(&machine, 0xf002), 0x1234);
}

fn program() -> Vec<u16> {
    let mut words = vec![
        0x020c, 0x1ee0, 0x1d01, // enable decrementer
        0x0200, 0x0007, 0xc800, 0xfffa, // reload every 28 clocks
        0x020c, 0xec00, 0x3000, // 16-bit LDCR, external bits 7600..760f
    ];
    for (address, byte) in [
        (0xe002, 0xa0),
        (0xe002, 0x81), // 16 KiB, enable frame INT
        (0xe002, 4),
        (0xe002, 0x87), // backdrop
        (0xe002, 0x34),
        (0xe002, 0x52), // write at 1234
        (0xe000, 0x5a),
        (0xe200, 0x8e),
        (0xe200, 0x0f),
        (0xe200, 0x90), // period 254, unmute
        (0xe200, 0xe5),
        (0xe200, 0xf3), // white noise
    ] {
        words.extend([0x0200, byte << 8, 0xd800, address]); // LI, MOVB
    }
    words.extend([
        0x020a, 4096, 0x060a, 0x16fe, // DEC / JNE past active display
        0xd060, 0xe002, 0x0340, // MOVB @status,R1 and IDLE
    ]);
    words
}

#[test]
fn firmware_drives_private_vram_audio_and_polling_only_frame_int() {
    let mut machine = boot(&program(), None);
    let mut output = Output::default();
    let edge = LINE_TICKS * u64::from(ACTIVE_LINES);
    capture(&mut machine, edge, &mut output);
    assert_eq!(machine.machine().video().vram()[0x1234], 0x5a);
    assert_eq!(machine.machine().sound().view().periods[0], 254);
    assert_eq!(machine.machine().sound().view().noise_ctrl, 5);
    assert!(!machine.machine().video().irq_asserted());
    capture(&mut machine, edge + 1, &mut output);
    assert!(machine.machine().video().irq_asserted());
    assert_eq!(machine.machine().cpu().flags() & 0x14, 0);
    capture(&mut machine, FIELD_TICKS, &mut output);
    assert_ne!(word(&machine, 0xf002) & 0x8000, 0);
    assert!(!machine.machine().video().irq_asserted());
    assert_eq!(output.pixels.len(), usize::from(PICTURE_DOTS) * 192);
    assert_eq!(
        output.pixels.last().unwrap().1,
        PixelCode(PixelCode::TI_COMPOSITE | 1 << 19 | 4)
    );
    assert_eq!(output.pcm[0], (0, [0; 2]));
    assert!(output.pcm.iter().any(|(_, frame)| frame[0] != 0));
    for (i, &(index, frame)) in (0_u64..).zip(&output.pcm) {
        assert_eq!(i, index);
        assert_eq!(frame[0], frame[1]);
        assert!(grid_tick(index, TICKS_PER_SECOND) < FIELD_TICKS);
    }
    assert!(grid_tick(machine.machine().audio_position(), TICKS_PER_SECOND) >= FIELD_TICKS);
}

#[test]
fn field_writer_keeps_borders_and_marks_partial_captures() {
    let mut machine = boot(&[0x0340], None);
    for complete in [true, false] {
        let mut lines = vec![SourceLine::default(); 192];
        let mut spans = vec![SourceSpan::default(); 192];
        let mut pixels = vec![PixelCode(0); usize::from(PICTURE_DOTS) * 192];
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut pixels);
        let field = machine.pyuta_field_target().unwrap();
        capture(&mut machine, field.target.edge, &mut writer);
        let result = machine.pyuta_finish_field(field, writer).unwrap();
        assert_eq!(result.source, SourceId::DiscreteTiVdp);
        assert_eq!(result.info.complete, complete);
        assert_eq!(result.lines.len(), 192);
        run(&mut machine, field.target.edge + 1);
    }
}

// Single-source per model, ePyuTa and MiSTer (U-5823).
#[test]
fn timed_contacts_are_ordered_atomic_and_visible_on_the_cpu_read_edge() {
    let mut machine = boot(
        &[
            0xc060, 0xe800, 0xc0a0, 0xea00, 0xc0e0, 0xec00, 0xc120, 0xee00, 0x0340,
        ],
        None,
    );
    // Reset and the address extension consume twenty clocks.
    let at = Time::md(21 * CPU_TICKS);
    let sl = Contact::Pad(Player::One, Button::Sl);
    let enter = Contact::Panel(Key::Enter);
    machine
        .pyuta_push_inputs(&[
            (Time::md(9000), enter, false),
            (at, sl, false),
            (at, Contact::Pad(Player::One, Button::Up), true),
            (at, Contact::Pad(Player::One, Button::Right), true),
            (at, Contact::Pad(Player::Two, Button::Sr), true),
            (at, Contact::Pad(Player::Two, Button::Down), true),
            (at, Contact::Panel(Key::ColorRight), true),
            (at, enter, true),
        ])
        .unwrap();
    run(&mut machine, at.edge);
    assert_eq!(machine.machine().board().inputs.rows(), [0; 4]);
    machine.pyuta_push_inputs(&[(at, sl, true)]).unwrap();
    let before = hash(&mut machine);
    assert_eq!(
        machine.pyuta_push_inputs(&[(at, enter, false), (Time::md(0), sl, false)]),
        Err(InputError::Time)
    );
    assert_eq!(
        machine.pyuta_push_inputs(&[(at, sl, true); INPUT_CAPACITY]),
        Err(InputError::Full)
    );
    assert_eq!(hash(&mut machine), before);
    run(&mut machine, 9000);
    assert_eq!(
        [0xf002, 0xf004, 0xf006, 0xf008].map(|a| word(&machine, a)),
        [0xc4ff, 0x04ff, 0x08ff, 0x18ff]
    );
    assert_eq!(machine.machine().board().inputs.read(Row::Functions), 4);
    run(&mut machine, 9001);
    assert_eq!(machine.machine().board().inputs.read(Row::Functions), 0);
}

#[test]
fn resume_between_bits_during_video_commands_and_across_ready_samples() {
    let words = program();
    let mut machine = boot(&words, None);
    let key = Contact::Panel(Key::Monitor);
    machine
        .pyuta_push_inputs(&[(Time::md(0), key, true), (Time::md(17_000), key, false)])
        .unwrap();
    let mut bits = 0;
    let mut controls = 0;
    let mut writes = 0;
    let mut sound = 0;
    let mut expiry = false;
    let mut recovery = machine.slot();
    for clock in 1..=450 {
        let at = Time::md(clock * CPU_TICKS + 1);
        assert_eq!(
            machine.run_until(&mut Play, at, &mut recovery),
            RunOutcome::Reached(at)
        );
        let m = machine.machine();
        Machine::validate_cut(&m.scalars(), m.config(), at).unwrap();
        let tx = *m.transaction();
        if !expiry && m.cpu().flags() & 8 != 0 {
            expiry = true;
            round_trip(&mut machine, &words);
        }
        match (tx.phase(), tx.target(), tx.req().addr) {
            (RecordPhase::Effected, 2, bit) => {
                assert_eq!(bit, 0x7600 + bits);
                bits += 1;
                if bits == 7 {
                    round_trip(&mut machine, &words);
                }
            }
            (RecordPhase::Granted, 1, 0xe002) => {
                controls += 1;
                if controls == 2 {
                    round_trip(&mut machine, &words);
                }
            }
            (RecordPhase::Granted, 1, 0xe000) => {
                writes += 1;
                round_trip(&mut machine, &words);
            }
            (RecordPhase::Granted, 1, 0xe200) => {
                sound += 1;
                round_trip(&mut machine, &words);
            }
            (RecordPhase::Effected, 1, 0xe200) => {
                let timing = tx.timing();
                let effect = timing.effect.unwrap();
                let end = timing.end.unwrap();
                assert!([1440, 1500].contains(&(end - effect)));
                assert_eq!(
                    machine.machine().board().sound_release(),
                    Board::ready_deadline(effect)
                );
                if at.edge == effect + 1 || at.edge == end + 1 - CPU_TICKS {
                    round_trip(&mut machine, &words);
                }
            }
            _ => {}
        }
        if tx.req().addr == 0xe000 && tx.phase() == RecordPhase::Granted {
            run(&mut machine, at.edge + CPU_TICKS);
            assert_eq!(machine.machine().video().vram()[0x1234], 0);
            round_trip(&mut machine, &words);
        }
    }
    assert_eq!((bits, controls, writes, sound, expiry), (16, 6, 1, 5, true));
    assert_eq!(machine.machine().board().inputs.rows(), [0; 4]);
}

#[test]
fn irregular_partitions_reproduce_every_dot_sample_and_state() {
    let words = program();
    let mut whole = boot(&words, None);
    let mut split = boot(&words, None);
    let mut a = Output::default();
    let mut b = Output::default();
    let end = FIELD_TICKS * 2 + 19;
    capture(&mut whole, end, &mut a);
    let mut slot = split.slot();
    let mut edge = 0;
    for delta in [1, 29, 30, 45, 59, 60, 61, 143, 1801, 17_701]
        .into_iter()
        .cycle()
    {
        edge = end.min(edge + delta);
        let at = Time::md(edge);
        assert_eq!(
            split.run_pyuta_with_output(&mut Play, at, &mut slot, &mut b),
            RunOutcome::Reached(at)
        );
        if edge == end {
            break;
        }
    }
    assert_eq!(a, b);
    assert_eq!(hash(&mut whole), hash(&mut split));
}

#[test]
fn failed_restores_leave_live_media_and_state_unchanged() {
    let cart = |byte| Some(Cartridge::new(vec![byte; 8192].into(), &[]).unwrap());
    let mut target = boot(&[0x0340], cart(1));
    run(&mut target, 8571);
    let before = hash(&mut target);
    let mut scratch = target.state_scratch();
    for other in [
        boot(&[0x1000], cart(1)),
        boot(&[0x0340], cart(2)),
        boot(&[0x0340], None),
    ] {
        let (file, mut directory) = save(&other);
        assert!(
            target
                .pyuta_load_file(&file, &mut scratch, &mut directory)
                .is_err()
        );
        assert_eq!(hash(&mut target), before);
    }
}

// Single-source READY connection (MiSTer, U-5822). Reset costs 18 clocks,
// each LI / MOVB pair 5 + 6. The first strobe is 30 ticks past a PSG edge
// so it waits 24 clocks, the others wait 25. Integrate one tick at a time
// independently of the scheduler's chunks and the mixer's partial areas.
#[test]
fn compare_stretched_sound_writes_with_direct_chip_and_pcm_grid() {
    let writes = [
        (29, 0x8e),
        (64, 0x0f),
        (100, 0x90),
        (136, 0xe5),
        (172, 0xf3),
    ];
    let mut words = vec![];
    for (_, byte) in writes {
        words.extend([0x0200, u16::from(byte) << 8, 0xd800, 0xe200]);
    }
    words.push(0x0340);
    let mut machine = boot(&words, None);
    let mut output = Output::default();
    let end = grid_tick(32, TICKS_PER_SECOND);
    capture(&mut machine, end, &mut output);
    assert_eq!(output.pcm.len(), 32);
    let mut reference = Psg::power_on(SOUND);
    let mut area = 0_i64;
    let mut from = 0;
    let mut index = 1;
    for tick in 1..end {
        area += i64::from(reference.output_milli());
        reference.advance_master_ticks(1);
        for (clock, byte) in writes {
            if tick == clock * CPU_TICKS {
                reference.write(byte);
            }
        }
        if tick == grid_tick(index, TICKS_PER_SECOND) {
            let duration = i64::try_from(tick - from).unwrap();
            let level = i16::try_from(area * 32_767 / (duration * 48_000)).unwrap();
            assert_eq!(
                output.pcm[usize::try_from(index).unwrap()],
                (index, [level; 2])
            );
            index += 1;
            from = tick;
            area = 0;
        }
    }
    assert_eq!(machine.machine().sound().state(), reference.state());
    capture(&mut machine, end + 1, &mut output);
    assert_eq!(output.pcm.last().unwrap().0, 32);
}
