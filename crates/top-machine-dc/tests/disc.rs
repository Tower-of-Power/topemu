// SPDX-License-Identifier: MPL-2.0
//! Discs made here, read and played by small programs.
mod common;

use core::num::NonZeroU64;
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use common::{Program, RAM, SECOND};
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_core::{Play, RunOutcome, System};
use top_dc::ConsoleProfile;
use top_disc::{CdMedia, CdSector, CdTrack, Frame, FrameSource, MediaFault, open_gdi};
use top_gdrom::Register;
use top_machine_dc::run::RunSinks;
use top_machine_dc::{Dc, DcBlockRunner, DcExt, DiscSet, LidAction, LidError, Machine, Setup};
use top_sh7750::play::Sh4PlayConfig;
use top_state::file::Directory;
use top_state::{Scratch, StateHash};
use top_time::Time;

/// When the disc has spun up and the program has read its sectors.
const READ: u64 = SECOND / 10 * 11;
const DRIVE: u32 = 0xA05F_7000;

/// Tracks 1 (data) and 2 (audio) of four frames; from frame 45,150 track 3
/// (data, eight frames) and track 4 (audio, six frames).
fn gdrom() -> CdMedia {
    let list = b"4\n1 0 4 2352 a 0\n2 4 0 2352 b 0\n3 45000 4 2048 c 0\n4 45008 0 2352 d 0\n";
    open_gdi(list, |name| {
        let (frames, size) = match name {
            "a" | "b" => (4, 2352),
            "c" => (8, 2048),
            _ => (6, 2352),
        };
        let mut bytes = Vec::new();
        for frame in 0..frames {
            let mut sector = vec![name.as_bytes()[0] + frame; size];
            if name == "a" {
                sector[15] = 1;
            }
            bytes.extend(sector);
        }
        Some(bytes)
    })
    .unwrap()
}

/// A compact disc with one audio track.
fn music() -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: false,
    };
    let sector = CdSector {
        raw: [1; 2352],
        subcode: [0; 96],
    };
    CdMedia::new(Box::new([track]), 160)
        .and_then(|media| media.with_sectors(vec![sector; 160].into()))
        .unwrap()
}

fn set(discs: Vec<CdMedia>) -> DiscSet {
    DiscSet::new(discs.into()).unwrap()
}

fn setup(program: &Program, discs: DiscSet) -> Setup {
    Setup {
        discs,
        ..program.setup(ConsoleProfile::default())
    }
}

/// `mov.b` of a value to a register of the drive.
fn write(program: &mut Program, register: u32, value: u32) {
    program
        .set(0, value)
        .set(1, DRIVE + register)
        .code(&[0x2100]);
}

/// Waits until the busy and request bits of the status are `wanted`.
fn wait(program: &mut Program, wanted: u16) {
    program.set(1, DRIVE + 0x18);
    // mov.b @r1,r0; and #0x88,r0; cmp/eq #wanted,r0; bf to the start
    program.code(&[0x6010, 0xC988, 0x8800 | wanted, 0x8BFB]);
}

fn packet(program: &mut Program, bytes: [u8; 12]) {
    write(program, 0x9C, 0xA0);
    wait(program, 8);
    program.set(1, DRIVE + 0x80);
    for pair in bytes.chunks_exact(2) {
        let word = u16::from_le_bytes([pair[0], pair[1]]);
        program.set(0, word.into()).code(&[0x2101]);
    }
}

/// Sleeps until the disc has spun up, and takes the word that it is there.
fn ready() -> Program {
    let mut program = Program::new();
    program.listen(0xA000_0000 - 0x600 + 0x200);
    program.store(&[(0xFFD8_000C, 13_200_000), (0xFFD8_0008, 13_200_000)]);
    program.store16(&[(0xFFD8_0010, 0x20), (0xFFD0_0004, 0xF000)]);
    program
        .set(0, 1)
        .set(1, 0xFFD8_0004)
        .code(&[0x2100, common::SLEEP, common::NOP]);
    packet(&mut program, [0; 12]);
    wait(&mut program, 0);
    program
}

/// The end of a program, and the interrupt routine that stops the timer.
fn finish(mut program: Program) -> Program {
    assert!(program.at < 0x200);
    program.at = 0x200;
    program.set(0, 0).set(1, 0xFFD8_0004).code(&[0x2100]);
    program
        .set(1, 0xFFD8_0010)
        .code(&[0x2101, 0x002B, common::NOP]);
    program
}

/// Reads two sectors of track 3 to main memory by DMA. The program has to
/// leave the boot ROM first, whose bus the transfer uses.
fn reader() -> Program {
    let mut program = ready();
    write(&mut program, 0x84, 1);
    let [_, a, b, c] = 45_150_u32.to_be_bytes();
    packet(&mut program, [0x30, 0x20, a, b, c, 0, 0, 0, 0, 0, 2, 0]);
    program.store(&[
        (DRIVE + 0x4B8, 0x8843_007F),
        (DRIVE + 0x404, 0x0C00_1000),
        (DRIVE + 0x408, 0x1000),
        (DRIVE + 0x40C, 1),
        (DRIVE + 0x414, 1),
        // mov.l r0,@r1; sleep; bra to it; nop
        (RAM + 0x800, 0x001B_2102),
        (RAM + 0x804, 0x0009_AFFD),
    ]);
    program.set(2, RAM + 0x800).set(1, DRIVE + 0x418);
    program.set(0, 1).code(&[0x422B, common::NOP]);
    finish(program)
}

fn sector_number(machine: &Machine) -> u16 {
    machine.board().drive.clone().read(Register::SectorNumber)
}

fn hash(system: &mut System<Dc>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn run_to(system: &mut System<Dc>, tick: u64) -> RunOutcome<core::convert::Infallible> {
    let mut recovery = system.slot();
    system.run_dc_with_output(&mut Play, Time::dc(tick), &mut recovery, &mut ())
}

#[test]
fn a_program_reads_a_disc_by_dma() {
    let setup = setup(&reader(), set(vec![gdrom()]));
    let mut machine = Machine::new(setup).unwrap();
    common::run(&mut machine, READ);
    let memory = &machine.main_memory()[0x1000..0x2001];
    assert!(memory[..0x800].iter().all(|&byte| byte == b'c'));
    assert!(memory[0x800..0x1000].iter().all(|&byte| byte == b'd'));
    assert_eq!(memory[0x1000], 0);
    // A paused GD-ROM.
    assert_eq!(sector_number(&machine), 0x81);
}

/// Keeps one side of the sound.
struct Heard(Vec<i16>);

impl FrameSink for Heard {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        for frame in batch.frames {
            assert_eq!(frame[0], frame[1]);
            self.0.push(frame[0]);
        }
    }
}

/// Plays track 4.
fn player() -> Setup {
    let mut program = ready();
    program.store(&[
        (0xA070_2800, 0x000F),
        // The left channel to the left only, the right one to the right.
        (0xA070_2040, 0x0F1F),
        (0xA070_2044, 0x0F0F),
    ]);
    let mut play = [0x20, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    play[2..5].copy_from_slice(&45_158_u32.to_be_bytes()[1..]);
    play[8..11].copy_from_slice(&45_164_u32.to_be_bytes()[1..]);
    packet(&mut program, play);
    program.halt();
    setup(&finish(program), set(vec![gdrom()]))
}

#[test]
fn the_music_of_a_disc_reaches_the_host() {
    let mut machine = Machine::new(player()).unwrap();
    let mut heard = Heard(Vec::new());
    machine
        .run(Time::dc(SECOND / 10 * 14), &mut heard, &mut ())
        .unwrap();
    let sound = heard.0;
    let start = sound.iter().position(|&side| side > 0x3000).unwrap();
    let end = sound.iter().rposition(|&side| side > 0x3000).unwrap();
    // Six frames of 1/75 second.
    assert!((3_835..=3_845).contains(&(end - start)), "{}", end - start);
    for frame in 0..6_i32 {
        let middle = start + 640 * usize::try_from(frame).unwrap() + 320;
        let wanted = 0x6464 + 0x101 * frame;
        let error = (i32::from(sound[middle]) - wanted).abs();
        assert!(error < 0x40, "frame {frame}: {}", sound[middle]);
    }
    assert_eq!(sound.last(), Some(&0));
}

#[test]
fn a_state_of_a_seek_plays_the_same_music() {
    let status = |system: &System<Dc>| sector_number(system.machine()) & 0xF;
    let mut system = Dc::power_on(player(), NonZeroU64::MIN).unwrap();
    assert!(matches!(run_to(&mut system, READ), RunOutcome::Reached(_)));
    assert_eq!(status(&system), 4, "the head moves");
    let mut scratch = Scratch::new(system.machine().scalars());
    let (size, entries) = system.dc_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let length = system.dc_save_file(&mut file, &mut scratch).unwrap();
    let mut other = Dc::power_on(player(), NonZeroU64::MIN).unwrap();
    let mut directory = Directory::new(entries);
    other
        .dc_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    for system in [&mut system, &mut other] {
        let outcome = run_to(system, SECOND / 10 * 12);
        assert!(matches!(outcome, RunOutcome::Reached(_)));
        assert_eq!(status(system), 3, "the music plays");
    }
    assert_eq!(hash(&mut system), hash(&mut other));
}

#[test]
fn a_disc_changes_under_the_open_lid() {
    let program = Program::new().halt().setup(ConsoleProfile::default());
    let setup = Setup {
        discs: set(vec![gdrom(), music()]),
        ..program
    };
    let mut system = Dc::power_on(setup, NonZeroU64::MIN).unwrap();
    assert_eq!(system.machine().disc_count(), 2);
    let closed = system.dc_move_lid(LidAction::Insert(1)).unwrap();
    assert_eq!(closed, Err(LidError::Closed));
    let spun_up = SECOND + SECOND / 10;
    assert!(matches!(
        run_to(&mut system, spun_up),
        RunOutcome::Reached(_)
    ));
    assert_eq!(sector_number(system.machine()), 0x81);

    system.dc_move_lid(LidAction::Open).unwrap().unwrap();
    assert_eq!(sector_number(system.machine()) & 0xF, 6);
    let missing = system.dc_move_lid(LidAction::Insert(2)).unwrap();
    assert_eq!(missing, Err(LidError::NoSuchDisc));
    system.dc_move_lid(LidAction::Insert(1)).unwrap().unwrap();
    system.dc_move_lid(LidAction::Close).unwrap().unwrap();
    assert_eq!(system.machine().lid(), (false, Some(1)));

    // A state of this moment goes on in the same way.
    let mut scratch = Scratch::new(system.machine().scalars());
    let (size, entries) = system.dc_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let length = system.dc_save_file(&mut file, &mut scratch).unwrap();
    let setup = |discs| Setup {
        discs,
        ..Program::new().halt().setup(ConsoleProfile::default())
    };
    let discs = set(vec![gdrom(), music()]);
    let mut other = Dc::power_on(setup(discs), NonZeroU64::MIN).unwrap();
    let mut directory = Directory::new(entries);
    other
        .dc_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    for system in [&mut system, &mut other] {
        let outcome = run_to(system, 2 * spun_up);
        assert!(matches!(outcome, RunOutcome::Reached(_)));
        // A paused audio disc.
        assert_eq!(sector_number(system.machine()), 0x01);
    }
    assert_eq!(hash(&mut system), hash(&mut other));

    let discs = set(vec![gdrom(), gdrom()]);
    let mut stranger = Dc::power_on(setup(discs), NonZeroU64::MIN).unwrap();
    let refused = stranger.dc_load_file(&file[..length], &mut scratch, &mut directory);
    assert!(refused.is_err(), "the second disc is another one");

    // The switch leaves the disc in the drive.
    let again = Dc::power_cycle(&system, NonZeroU64::MIN).unwrap();
    assert_eq!(again.machine().lid(), (false, Some(1)));
}

/// A disc image that cannot always be read.
struct Loose {
    disc: CdMedia,
    lost: Arc<AtomicBool>,
}

impl FrameSource for Loose {
    fn identity(&self) -> [u8; 32] {
        self.disc.media_digest()
    }

    fn media_digest(&self) -> [u8; 32] {
        self.disc.media_digest()
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if self.lost.load(Ordering::Relaxed) {
            return Err(MediaFault {
                frame,
                container: "test".into(),
                path: "disc".into(),
                code: 5,
                reason: "gone".into(),
            });
        }
        self.disc.read_normalized(frame, out)
    }
}

fn loose(lost: bool) -> (System<Dc>, Arc<AtomicBool>) {
    let lost = Arc::new(AtomicBool::new(lost));
    let disc = gdrom();
    let source = Loose {
        disc: disc.clone(),
        lost: Arc::clone(&lost),
    };
    let layout = Arc::clone(disc.layout().unwrap());
    let disc = CdMedia::with_layout(disc.tracks().into(), layout)
        .unwrap()
        .with_frame_source(Arc::new(source))
        .unwrap();
    let setup = setup(&reader(), set(vec![disc]));
    (Dc::power_on(setup, NonZeroU64::MIN).unwrap(), lost)
}

/// Crate note 17.
#[test]
fn a_run_goes_on_when_the_disc_can_be_read_again() {
    let (mut system, lost) = loose(true);
    let mut cuts = [Time::dc(0); 2];
    for cut in &mut cuts {
        let outcome = run_to(&mut system, READ);
        let RunOutcome::MediaFault { cut: at, fault } = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!((fault.frame, fault.code), (45_150, 5));
        assert_eq!(system.cut(), at);
        *cut = at;
    }
    assert_eq!(cuts[0], cuts[1]);
    assert!((SECOND..READ).contains(&cuts[0].edge));
    lost.store(false, Ordering::Relaxed);
    let (mut whole, _) = loose(false);
    for system in [&mut system, &mut whole] {
        assert!(matches!(run_to(system, READ), RunOutcome::Reached(_)));
        assert_eq!(system.machine().main_memory()[0x1FFF], b'd');
    }
    assert_eq!(hash(&mut system), hash(&mut whole));
}

/// Like [`run_to`], with the block engine.
fn blocks_to(
    system: &mut System<Dc>,
    tick: u64,
    blocks: &mut DcBlockRunner,
) -> RunOutcome<core::convert::Infallible> {
    let mut recovery = system.slot();
    let sinks = RunSinks {
        frame: &mut (),
        aux: None::<&mut ()>,
        traffic: None,
    };
    system.run_dc_blocks(
        &mut Play,
        Time::dc(tick),
        &mut recovery,
        sinks,
        blocks,
        None,
    )
}

/// The block engine stops at the same fault, and starts again from it.
#[test]
fn blocks_meet_the_same_media_fault_and_go_on_after_it() {
    let (mut exact, _) = loose(true);
    let (mut play, lost) = loose(true);
    let mut blocks = DcBlockRunner::default();
    let expected = run_to(&mut exact, READ);
    assert!(matches!(expected, RunOutcome::MediaFault { .. }));
    for _ in 0..2 {
        assert_eq!(blocks_to(&mut play, READ, &mut blocks), expected);
        assert_eq!(play.cut(), exact.cut());
        assert_eq!(hash(&mut play), hash(&mut exact));
    }
    lost.store(false, Ordering::Relaxed);
    let outcome = blocks_to(&mut play, READ, &mut blocks);
    assert!(matches!(outcome, RunOutcome::Reached(_)), "{outcome:?}");
    let (mut whole, _) = loose(false);
    run_to(&mut whole, READ);
    assert_eq!(hash(&mut play), hash(&mut whole));
}

/// ADR-0076 §7.4: a file written at an uneven cut, with a command or a
/// transfer of the drive pending, loads with the engine switched the other
/// way. The run ends in the state of one that was never cut.
#[test]
fn files_at_uneven_cuts_go_from_blocks_to_the_reference_and_back() {
    let power_on = || Dc::power_on(setup(&reader(), set(vec![gdrom()])), NonZeroU64::MIN).unwrap();
    let mut whole = power_on();
    run_to(&mut whole, READ);
    let expected = hash(&mut whole);
    for config in [Sh4PlayConfig::new(), Sh4PlayConfig::disabled()] {
        let mut blocks = DcBlockRunner::new(config);
        let mut system = power_on();
        let mut on = true;
        let cuts = (0..9).map(|n| SECOND - 12_345_679 + n * ((READ - SECOND) / 9 + 1_237));
        for cut in cuts.chain([READ]) {
            let outcome = if on {
                blocks_to(&mut system, cut, &mut blocks)
            } else {
                run_to(&mut system, cut)
            };
            assert!(matches!(outcome, RunOutcome::Reached(_)), "{outcome:?}");
            let mut scratch = system.state_scratch();
            let (bound, entries) = system.dc_file_requirements(&mut scratch).unwrap();
            let mut file = vec![0; bound];
            let length = system.dc_save_file(&mut file, &mut scratch).unwrap();
            system = power_on();
            system
                .dc_load_file(&file[..length], &mut scratch, &mut Directory::new(entries))
                .unwrap();
            on = !on;
        }
        assert_eq!(hash(&mut system), expected);
        let executed = blocks.engine().stats().blocks_executed;
        assert_eq!(executed > 0, config.enabled, "{executed}");
    }
}

#[test]
fn drive_log_commits_only_the_replayed_prefix_and_preserves_it_on_retry() {
    use top_machine_dc::run::TrafficLog;
    use top_machine_dc::traffic::Submission;

    let (mut system, lost) = loose(true);
    let mut log = TrafficLog::default();
    log.history.gdrom.reset(3);
    let mut recovery = system.slot();
    let mut attempt = |log: &mut TrafficLog| {
        let sinks = RunSinks {
            frame: &mut (),
            aux: None::<&mut ()>,
            traffic: Some(log),
        };
        system.run_dc_with_sinks(&mut Play, Time::dc(READ), &mut recovery, sinks)
    };
    let RunOutcome::MediaFault { cut, .. } = attempt(&mut log) else {
        panic!("missing media fault");
    };
    let commands = |log: &TrafficLog| {
        log.history
            .gdrom
            .entries()
            .map(|event| (event.tick, event.command))
            .collect::<Vec<_>>()
    };
    let first = commands(&log);
    assert_eq!((first.len(), log.history.gdrom.dropped()), (3, 1));
    assert_eq!(first[0].1, Submission::Packet([0; 12]));
    assert_eq!(
        first[1].1,
        Submission::Ata {
            opcode: 0xA0,
            accepted: true
        }
    );
    assert!(matches!(first[2].1, Submission::Packet([0x30, 0x20, ..])));
    assert!(first[2].0 < cut.edge);
    assert!(matches!(attempt(&mut log), RunOutcome::MediaFault { cut: at, .. } if at == cut));
    lost.store(false, Ordering::Relaxed);
    assert!(matches!(attempt(&mut log), RunOutcome::Reached(_)));
    assert_eq!(commands(&log), first);
    assert_eq!(log.history.gdrom.dropped(), 1);
    assert_eq!(system.machine().main_memory()[0x1FFF], b'd');
}
