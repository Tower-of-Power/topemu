// SPDX-License-Identifier: MPL-2.0
//! A host at the registers of the SCSI controller.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::{
    num::NonZeroU64,
    sync::atomic::{AtomicBool, Ordering},
};

use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_core::{Play, RunOutcome, System};
use top_disc::{CdMedia, CdSector, CdTrack, Frame, FrameSource, SectorKind, cdrom, mode2};
use top_pippin::map::{DmaChannel, IO_BASE, Interrupt};
use top_ppc::{Access, Size};
use top_state::{Slot, StateHash, file::Directory};
use top_time::Time;

use super::*;
use crate::{
    Launch, Machine, Pippin, PippinExt,
    run::owner,
    tests::{LOOP, Program, hash, run_to},
};

const BASE: u32 = IO_BASE + 0x1_8000;
const CHANNEL: u32 = IO_BASE + DmaChannel::ScsiFast.registers();
/// Where the DMA commands and the data are in memory.
const COMMANDS: u32 = 0x4000;
const DATA: u32 = 0x5000;

const ALL: u8 = interrupt::DONE | interrupt::EXCEPTION | interrupt::ERROR;
const GOOD: u8 = 0;
const CHECK: u8 = 2;

const TEST_UNIT_READY: [u8; 6] = [0; 6];
const EJECT: [u8; 6] = [0x1B, 0, 0, 0, 2, 0];
/// The word with the tray, in the video controller.
const PINS: u32 = 0xF080_0068;
const TRAY_CLOSED: u64 = 1 << 27;

const fn seek(sector: u8) -> [u8; 6] {
    [0x0B, 0, 0, sector, 0, 0]
}

/// READ of one sector.
const fn read_one(sector: u8) -> [u8; 6] {
    [8, 0, 0, sector, 1, 0]
}

/// A disc of ten sectors, each filled with its number and `mark`.
fn disc(mark: u8) -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let sector = |frame: u32| {
        let mut raw = [0; 2352];
        raw[..12].copy_from_slice(&mode2::SYNC);
        raw[15] = 1;
        raw[16..2064].fill(mark | frame.saturating_sub(150) as u8);
        let edc = cdrom::edc(&raw[..2064]).to_le_bytes();
        raw[2064..2068].copy_from_slice(&edc);
        CdSector {
            raw,
            subcode: [0; 96],
        }
    };
    CdMedia::new(Box::new([track]), 160)
        .and_then(|disc| disc.with_sectors((0..160).map(sector).collect()))
        .unwrap()
}

fn set(discs: Vec<CdMedia>) -> DiscSet {
    DiscSet::new(discs.into()).unwrap()
}

/// Lets the drive alone go on until the disc turns and the head has arrived.
/// The console would need tens of millions of steps for that.
fn spin_up(machine: &mut Machine) {
    let disc = &mut machine.board.disc;
    let inside = disc.inside().and_then(|at| disc.discs.disc(at));
    disc.drive
        .run(2 * top_scsi_cdrom::CLOCK_HZ, inside)
        .unwrap();
    // The controller sees the lines of the drive.
    disc.run(disc.at).unwrap();
}

fn read(machine: &mut Machine, register: Register) -> u8 {
    let address = BASE + register as u32 * 0x10;
    let value = machine.board.read(address, Size::Byte, Access::Read);
    assert_eq!(machine.board.refusal, None);
    value.unwrap() as u8
}

fn write(machine: &mut Machine, register: Register, value: u8) {
    let address = BASE + register as u32 * 0x10;
    let done = machine.board.write(address, Size::Byte, value.into());
    assert_eq!((done, machine.board.refusal), (Ok(()), None));
}

fn write_channel(machine: &mut Machine, offset: u32, value: u32) {
    let value = value.swap_bytes().into();
    let done = machine.board.write(CHANNEL + offset, Size::Word, value);
    assert_eq!((done, machine.board.refusal), (Ok(()), None));
}

/// Whether nobody holds the bus, as the controller sees it. A reset closes
/// the way of the program to the register.
fn bus_is_free(machine: &mut Machine) -> bool {
    let offset = Register::BusStatus1 as u32 * 0x10;
    machine.board.disc.read(offset) == Some(0)
}

/// A machine that loops, with a channel program for 36 bytes in memory.
fn start() -> Machine {
    start_with(DiscSet::default())
}

fn start_with(discs: DiscSet) -> Machine {
    let mut program = Program::new();
    program
        .open_io()
        .commands(COMMANDS, &[[0x3000_0024, DATA, 0], [0x7000_0000, 0, 0]])
        .word(LOOP);
    let launch = Launch {
        discs,
        ..program.launch()
    };
    let mut machine = Machine::new(launch).unwrap();
    machine.run(500).unwrap();
    write(&mut machine, Register::InterruptMask, ALL);
    machine
}

/// Runs until the controller reports, and takes the report. With `cuts`,
/// every device comes to the present moment after each part, as at a cut.
#[track_caller]
fn wait(machine: &mut Machine, cuts: bool) -> u8 {
    let end = machine.clock() + 1_000_000;
    loop {
        machine.advance().unwrap();
        // Before the cut, which would show the report a part too early.
        if machine.board.disc.mesh.interrupt() {
            break;
        }
        if cuts {
            let now = machine.now().edge;
            machine.settle(now).unwrap();
        }
        assert!(
            machine.clock() < end,
            "no report: {:?}, {:?}",
            machine.board.disc.mesh,
            machine.board.disc.drive.view()
        );
    }
    let report = read(machine, Register::Interrupt);
    write(machine, Register::Interrupt, report);
    report
}

#[track_caller]
fn step(machine: &mut Machine, sequence: u8, cuts: bool) {
    write(machine, Register::Sequence, sequence);
    assert_eq!(wait(machine, cuts), interrupt::DONE, "{sequence:#04x}");
}

fn count(machine: &mut Machine, count: u16) {
    let [high, low] = count.to_be_bytes();
    write(machine, Register::CountHigh, high);
    write(machine, Register::CountLow, low);
}

fn output(machine: &mut Machine, sequence: u8, bytes: &[u8], cuts: bool) {
    count(machine, bytes.len() as u16);
    write(machine, Register::Sequence, sequence);
    for &byte in bytes {
        write(machine, Register::Fifo, byte);
    }
    assert_eq!(wait(machine, cuts), interrupt::DONE);
}

/// Selects the drive and sends a command.
#[track_caller]
fn command(machine: &mut Machine, block: &[u8], cuts: bool) {
    step(machine, 1, cuts);
    write(machine, Register::Destination, NUMBER);
    step(machine, 0x22, cuts);
    output(machine, 7, &[0x80], cuts);
    output(machine, 3, block, cuts);
}

/// Takes the status, and lets the bus go after the last message.
#[track_caller]
fn finish(machine: &mut Machine, cuts: bool) -> u8 {
    count(machine, 1);
    step(machine, 4, cuts);
    let status = read(machine, Register::Fifo);
    leave(machine, cuts);
    status
}

/// Takes the last message and lets the bus go.
#[track_caller]
fn leave(machine: &mut Machine, cuts: bool) {
    count(machine, 1);
    step(machine, 8, cuts);
    assert_eq!(read(machine, Register::Fifo), 0);
    step(machine, 9, cuts);
    assert!(bus_is_free(machine));
}

/// Key and additional codes of REQUEST SENSE, through the FIFO.
fn sense(machine: &mut Machine) -> [u8; 3] {
    command(machine, &[3, 0, 0, 0, 14, 0], false);
    count(machine, 14);
    step(machine, 6, false);
    let bytes: Vec<_> = (0..14).map(|_| read(machine, Register::Fifo)).collect();
    assert_eq!(finish(machine, false), GOOD);
    [bytes[2] & 15, bytes[12], bytes[13]]
}

/// A command without data. Returns its status, with the sense data if there
/// are any.
#[track_caller]
fn plain(machine: &mut Machine, block: [u8; 6]) -> Result<(), [u8; 3]> {
    command(machine, &block, false);
    if finish(machine, false) == GOOD {
        Ok(())
    } else {
        Err(sense(machine))
    }
}

/// Brings the head to a sector and reads it through channel 10.
#[track_caller]
fn read_sector(machine: &mut Machine, sector: u8, cuts: bool) {
    command(machine, &seek(sector), cuts);
    // The wait for the status hands over the last byte of the command. The
    // drive then takes 0.2 ms to start.
    count(machine, 1);
    write(machine, Register::Sequence, 4);
    machine.run(20_000).unwrap();
    spin_up(machine);
    assert_eq!(wait(machine, cuts), interrupt::DONE);
    assert_eq!(read(machine, Register::Fifo), GOOD);
    leave(machine, cuts);
    command(machine, &read_one(sector), cuts);
    // The count of the command, then its address.
    let commands = [[0x3000_0800_u32, DATA, 0, 0], [0x7000_0000, 0, 0, 0]];
    let bytes: Vec<_> = commands
        .as_flattened()
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect();
    for (address, byte) in (COMMANDS..).zip(bytes) {
        let done = machine.board.write(address, Size::Byte, byte.into());
        assert_eq!(done, Ok(()));
    }
    // The run bit has to go down before it starts the channel again.
    write_channel(machine, dma::register::CONTROL, 0x8000_0000);
    write_channel(machine, dma::register::COMMAND, COMMANDS);
    write_channel(machine, dma::register::CONTROL, 0x8000_8000);
    count(machine, 2048);
    step(machine, 0x86, cuts);
    assert_eq!(finish(machine, cuts), GOOD);
}

/// The sector that [`read_sector`] has put in memory.
fn sector(machine: &Machine) -> u8 {
    let bytes = &machine.board().memory().ram().bytes()[DATA as usize..][..2048];
    assert!(bytes.iter().all(|byte| *byte == bytes[0]));
    bytes[0]
}

fn tray_is_closed(machine: &mut Machine) -> bool {
    let pins = machine.board.read(PINS, Size::Word, Access::Read);
    pins.unwrap() & TRAY_CLOSED != 0
}

/// INQUIRY with its data through channel 10.
fn inquire(machine: &mut Machine, cuts: bool) {
    command(machine, &[0x12, 0, 0, 0, 36, 0], cuts);
    write_channel(machine, dma::register::COMMAND, COMMANDS);
    write_channel(machine, dma::register::CONTROL, 0x8000_8000);
    count(machine, 36);
    step(machine, 0x86, cuts);
    assert_eq!(finish(machine, cuts), GOOD);
}

fn data(machine: &Machine) -> &[u8] {
    &machine.board().memory().ram().bytes()[DATA as usize..][..36]
}

#[test]
fn the_drive_names_itself_through_dma() {
    let mut machine = start();
    inquire(&mut machine, false);
    assert_eq!(data(&machine), PROFILE.inquiry);
    let channel = &machine.board().channels()[DmaChannel::ScsiFast as usize];
    // The channel has stopped behind its two commands.
    let status = channel.read(dma::register::STATUS).unwrap();
    assert_eq!(status & u32::from(dma::status::ACTIVE), 0);
}

#[test]
fn a_drive_without_a_disc_says_so() {
    let mut machine = start();
    // The reset comes first.
    for expected in [[6, 0x29, 0], [2, 0xB0, 0], [2, 0xB0, 0]] {
        command(&mut machine, &[0; 6], false);
        assert_eq!(finish(&mut machine, false), CHECK);
        assert_eq!(sense(&mut machine), expected);
    }
    // An eject opens the empty tray, which is no change of the disc.
    assert_eq!(plain(&mut machine, EJECT), Ok(()));
    assert!(machine.board.disc.tray().is_open());
    assert_eq!(plain(&mut machine, TEST_UNIT_READY), Err([2, 0xB0, 0]));
}

#[test]
fn a_disc_is_read_through_dma() {
    let mut machine = start_with(set(vec![disc(0x40)]));
    assert_eq!(plain(&mut machine, TEST_UNIT_READY), Err([6, 0x29, 0]));
    assert_eq!(plain(&mut machine, TEST_UNIT_READY), Ok(()));
    for number in [0, 7] {
        read_sector(&mut machine, number, false);
        assert_eq!(sector(&machine), 0x40 | number);
    }
    // The disc ends before sector 10.
    assert_eq!(plain(&mut machine, read_one(10)), Err([5, 0x21, 0]));
}

#[test]
fn the_user_changes_the_disc() {
    let mut machine = start_with(set(vec![disc(0x40), disc(0x80)]));
    assert_eq!(plain(&mut machine, TEST_UNIT_READY), Err([6, 0x29, 0]));
    let act = |machine: &mut Machine, action| machine.board.move_tray(action);
    let closed = Err(TrayError::Disc(LidError::Closed));
    assert_eq!(act(&mut machine, LidAction::Insert(1)), closed);
    assert_eq!(act(&mut machine, LidAction::Remove), closed);
    assert!(tray_is_closed(&mut machine));

    assert_eq!(act(&mut machine, LidAction::Open), Ok(()));
    assert!(!tray_is_closed(&mut machine));
    for expected in [[6, 0x28, 0], [2, 0xB0, 0]] {
        assert_eq!(plain(&mut machine, TEST_UNIT_READY), Err(expected));
    }
    let missing = Err(TrayError::Disc(LidError::NoSuchDisc));
    assert_eq!(act(&mut machine, LidAction::Insert(2)), missing);
    assert_eq!(act(&mut machine, LidAction::Insert(1)), Ok(()));
    // A disc on the open tray is not in the drive.
    assert_eq!(plain(&mut machine, TEST_UNIT_READY), Err([2, 0xB0, 0]));
    assert_eq!(act(&mut machine, LidAction::Close), Ok(()));
    assert!(tray_is_closed(&mut machine));
    assert_eq!(plain(&mut machine, TEST_UNIT_READY), Err([6, 0x28, 0]));
    read_sector(&mut machine, 2, false);
    assert_eq!(sector(&machine), 0x82);

    // The reset button does not move the tray.
    let tray = machine.board.disc.tray();
    machine.reset();
    assert_eq!(machine.board.disc.tray(), tray);
    assert_eq!(tray.disc(), Some(1));
}

#[test]
fn the_tray_opens_during_a_read() {
    let mut machine = start_with(set(vec![disc(0x40)]));
    assert_eq!(plain(&mut machine, TEST_UNIT_READY), Err([6, 0x29, 0]));
    command(&mut machine, &read_one(3), false);
    count(&mut machine, 16);
    write(&mut machine, Register::Sequence, 6);
    machine.run(20_000).unwrap();
    assert!(!machine.board.disc.mesh.interrupt());
    assert_eq!(machine.board.move_tray(LidAction::Open), Ok(()));
    // The drive goes on to its status, which is another phase.
    let report = interrupt::DONE | interrupt::EXCEPTION;
    assert_eq!(wait(&mut machine, false), report);
    assert_eq!(finish(&mut machine, false), CHECK);
    assert_eq!(sense(&mut machine), [6, 0x28, 0]);
}

#[test]
fn a_program_locks_and_opens_the_tray() {
    let mut machine = start_with(set(vec![disc(0x40)]));
    assert_eq!(plain(&mut machine, TEST_UNIT_READY), Err([6, 0x29, 0]));
    let lock = |on| [0x1E, 0, 0, 0, on, 0];
    assert_eq!(plain(&mut machine, lock(1)), Ok(()));
    let open = machine.board.move_tray(LidAction::Open);
    assert_eq!(open, Err(TrayError::Locked));
    assert!(plain(&mut machine, EJECT).is_err());
    assert!(tray_is_closed(&mut machine));

    assert_eq!(plain(&mut machine, lock(0)), Ok(()));
    assert_eq!(plain(&mut machine, EJECT), Ok(()));
    assert!(!tray_is_closed(&mut machine));
    let tray = machine.board.disc.tray();
    assert_eq!((tray.is_open(), tray.disc()), (true, Some(0)));
    assert_eq!(plain(&mut machine, TEST_UNIT_READY), Err([6, 0x28, 0]));
    // A lock does not hold a tray that is open already.
    assert_eq!(plain(&mut machine, lock(1)), Ok(()));
    assert_eq!(machine.board.move_tray(LidAction::Open), Ok(()));
}

#[test]
fn a_disc_without_tracks_is_refused() {
    let empty = CdMedia::default();
    let launch = Launch {
        discs: set(vec![disc(0), empty]),
        ..Program::new().launch()
    };
    let error = Machine::new(launch).err();
    assert_eq!(error, Some(crate::BuildError::EmptyDisc));
}

#[test]
fn nobody_else_is_on_the_bus() {
    let mut machine = start();
    step(&mut machine, 1, false);
    write(&mut machine, Register::Destination, 0);
    write(&mut machine, Register::TimeOut, 1);
    write(&mut machine, Register::Sequence, 0x22);
    let from = machine.clock();
    let report = wait(&mut machine, false);
    assert_eq!(report, interrupt::DONE | interrupt::EXCEPTION);
    // 10 ms.
    let passed = machine.clock() - from;
    assert!((659_900..660_100).contains(&passed), "{passed}");
}

#[test]
fn a_report_reaches_the_interrupt_and_the_channel() {
    let mut machine = start();
    let lines = |machine: &Machine| {
        let board = machine.board();
        let level = board.interrupts().read(0x2C).unwrap() & Interrupt::ScsiFast.mask() != 0;
        let channel = &board.channels()[DmaChannel::ScsiFast as usize];
        let status = channel.read(dma::register::STATUS).unwrap();
        (level, status & 0xE0)
    };
    assert_eq!(lines(&machine), (false, 0xE0));
    write(&mut machine, Register::Sequence, 1);
    machine.run(300).unwrap();
    assert_eq!(lines(&machine), (true, 0xC0));
    // The mask holds the interrupt back and not the status.
    write(&mut machine, Register::InterruptMask, 0);
    assert_eq!(lines(&machine), (false, 0xC0));
    write(&mut machine, Register::InterruptMask, ALL);
    write(&mut machine, Register::Interrupt, interrupt::DONE);
    assert_eq!(lines(&machine), (false, 0xE0));
    write(&mut machine, Register::Sequence, 0x42);
    assert_eq!(lines(&machine), (true, 0x40));
    machine.reset();
    assert_eq!(lines(&machine), (false, 0xE0));
}

#[test]
fn a_reset_ends_a_command() {
    let mut machine = start();
    command(&mut machine, &[0; 6], false);
    machine.reset();
    assert!(bus_is_free(&mut machine));
    assert_eq!(*machine.board().disc().controller(), Mesh::new(DISCRETE_ID));
    machine.run(500).unwrap();
    write(&mut machine, Register::InterruptMask, ALL);
    inquire(&mut machine, false);
    assert_eq!(data(&machine), PROFILE.inquiry);
}

#[test]
fn stopping_at_every_part_changes_nothing() {
    let run = |cuts| {
        let mut machine = start_with(set(vec![disc(0x40)]));
        assert_eq!(plain(&mut machine, TEST_UNIT_READY), Err([6, 0x29, 0]));
        read_sector(&mut machine, 5, cuts);
        let now = machine.now().edge;
        machine.settle(now).unwrap();
        machine
    };
    let (whole, parts) = (run(false), run(true));
    assert_eq!(whole.clock(), parts.clock());
    let states = |machine: &Machine| -> [u64; 2] {
        let disc = machine.board().disc();
        [
            top_state::scalar_hash([0; 4], [0; 4], &disc.scalars()),
            top_state::scalar_hash([0; 4], [0; 4], &disc.drive.state()),
        ]
    };
    assert_eq!(states(&whole), states(&parts));
    assert_eq!(whole.board.channels, parts.board.channels);
    let lines = |machine: &Machine| machine.board.interrupts.read(0x2C);
    assert_eq!(lines(&whole), lines(&parts));
    assert_eq!((sector(&whole), sector(&parts)), (0x45, 0x45));
    assert_eq!(whole.cpu(), parts.cpu());
}

/// Sequence and count of each phase after a command.
type Phases = [(u8, u8)];

/// The phases that end a command without data.
const STATUS: &Phases = &[(4, 1), (8, 1), (9, 0)];

/// The program of a console that selects the drive, sends it a command and
/// goes through the phases after it, for each command. The drive starts when
/// the controller lets go of the last byte of the command, which it does for
/// the next sequence.
fn busy(commands: &[(&[u8], &Phases)]) -> Program {
    let mut program = Program::new();
    program.open_io();
    let store = |program: &mut Program, register: Register, value: u8| {
        program
            .set(30, BASE + register as u32 * 0x10)
            .set(31, value.into())
            // stb r31, 0(r30)
            .word(0x9BFE_0000);
    };
    store(&mut program, Register::Destination, NUMBER);
    for (block, phases) in commands {
        let before: [(u8, u8, &[u8]); 4] = [
            (1, 0, &[]),
            (0x22, 0, &[]),
            (7, 1, &[0x80]),
            (3, block.len() as u8, block),
        ];
        let after = phases
            .iter()
            .map(|&(sequence, count)| (sequence, count, &[][..]));
        for (sequence, count, bytes) in before.into_iter().chain(after) {
            store(&mut program, Register::CountLow, count);
            store(&mut program, Register::Sequence, sequence);
            for &byte in bytes {
                store(&mut program, Register::Fifo, byte);
            }
            program
                .set(1, BASE + Register::Interrupt as u32 * 0x10)
                // lbz r2, 0(r1); cmpwi r2, 0; beq -8
                .words(&[0x8841_0000, 0x2C02_0000, 0x4182_FFF8]);
            store(&mut program, Register::Interrupt, ALL);
            if bytes.is_empty() {
                program.set(1, BASE + Register::Fifo as u32 * 0x10);
                for _ in 0..count {
                    // lbz r2, 0(r1)
                    program.word(0x8841_0000);
                }
            }
        }
    }
    program.word(LOOP);
    program
}

#[test]
fn a_cut_changes_nothing_inside_a_command() {
    let program = busy(&[(&TEST_UNIT_READY, &[(4, 1)])]);
    let end = 16_000;
    let power_on = || Pippin::power_on(program.launch(), NonZeroU64::MIN).unwrap();
    let mut whole = power_on();
    run_to(&mut whole, end);
    let expected: StateHash = hash(&mut whole);
    let disc = whole.machine().board().disc();
    let view = disc.drive().view();
    let pc = whole.machine().cpu().reg.pc;
    assert_eq!(
        view.status,
        CHECK,
        "{view:?}, {:?}, {pc:#x}",
        disc.controller()
    );

    let mut parts = power_on();
    let mut first: Slot<Machine> = parts.slot();
    let mut kept: Slot<Machine> = parts.slot();
    parts.save(&mut first).unwrap();
    let mut clock = 0;
    while clock < end {
        clock = (clock + 1 + clock * 5 % 83).min(end);
        run_to(&mut parts, clock);
        parts.save(&mut kept).unwrap();
        parts.load(&mut first).unwrap();
        parts.load(&mut kept).unwrap();
    }
    assert_eq!(hash(&mut parts), expected);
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
        let sector = self.disc.sector(frame).expect("a frame of the disc");
        out.raw = sector.raw;
        out.subcode = sector.subcode;
        out.kind = if self.disc.tracks()[0].data {
            SectorKind::Mode1
        } else {
            SectorKind::Audio
        };
        Ok(())
    }
}

/// The frames of sound, without a gap.
#[derive(Default)]
struct Frames(Vec<[i16; 2]>);

impl FrameSink for Frames {
    fn wants_pixels(&self) -> bool {
        false
    }

    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert!(self.0.is_empty() || batch.first == self.0.len() as u64);
        self.0.resize(batch.first as usize, [0; 2]);
        self.0.extend_from_slice(batch.frames);
    }
}

/// A console with a disc, and the switch that makes the disc unreadable.
fn with_loose(program: &Program, image: &CdMedia) -> (System<Pippin>, Arc<AtomicBool>) {
    let lost = Arc::new(AtomicBool::new(false));
    let source = Loose {
        disc: image.clone(),
        lost: Arc::clone(&lost),
    };
    let image = CdMedia::new(image.tracks().into(), image.lead_out())
        .and_then(|disc| disc.with_frame_source(Arc::new(source)))
        .unwrap();
    let launch = Launch {
        discs: set(vec![image]),
        ..program.launch()
    };
    let system = Pippin::power_on(launch, NonZeroU64::MIN).unwrap();
    (system, lost)
}

/// Core clocks until the program of [`reading`] waits for a seek.
const SEEKS: u64 = 40_000;
/// Core clocks until it has the bytes of the sector.
const HAS_READ: u64 = SEEKS + 290_000;

/// A console that reads a sector whose head is in place, at [`SEEKS`], and
/// the switch that makes the disc unreadable.
fn reading() -> (System<Pippin>, Arc<AtomicBool>) {
    let program = busy(&[
        (&TEST_UNIT_READY, STATUS),
        (&seek(3), STATUS),
        (&read_one(3), &[(6, 16)]),
    ]);
    let (mut system, lost) = with_loose(&program, &disc(0x40));
    run_to(&mut system, SEEKS);
    let access = system.access(&owner::KEY).admit(|machine| {
        spin_up(machine);
        Ok::<_, top_state::StateError>(())
    });
    access.unwrap();
    (system, lost)
}

/// Crate note 26: the run stops at a cut with the error of the host, and goes
/// on from there when the disc can be read.
#[test]
fn a_sector_that_cannot_be_read_stops_the_run() {
    let at = |clock| Time::pippin(clock * PippinTimebase::CORE_CLOCK);
    let (mut system, lost) = reading();
    let mut start = system.slot();
    system.save(&mut start).unwrap();
    run_to(&mut system, HAS_READ);
    assert_eq!(system.machine().cpu().reg.gpr[2], 0x43);
    let expected = hash(&mut system);

    system.load(&mut start).unwrap();
    lost.store(true, Ordering::Relaxed);
    let mut recovery = system.slot();
    let mut heard = Frames::default();
    let end = at(HAS_READ);
    let outcome = system.run_pippin_with_output(&mut Play, end, &mut recovery, &mut heard);
    let RunOutcome::MediaFault { cut, fault } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!((fault.frame, fault.code), (153, 5));
    assert_eq!(system.cut(), cut);
    // The host has no sound of the time after the cut.
    assert_eq!(
        heard.0.len() as u64,
        cut.edge.div_ceil(PippinTimebase::HOST_SAMPLE)
    );
    let mut stopped = system.slot();
    system.save(&mut stopped).unwrap();
    let state = hash(&mut system);
    // To go on without the disc gives the same end.
    let again = system.run_until(&mut Play, at(HAS_READ), &mut recovery);
    let fault = RunOutcome::MediaFault { cut, fault };
    assert_eq!(again, fault);
    assert_eq!((system.cut(), hash(&mut system)), (cut, state));

    // The kernel's own loop, and a target at each clock around the sector.
    let clock = cut.edge / PippinTimebase::CORE_CLOCK;
    system.load(&mut start).unwrap();
    run_to(&mut system, clock - 8);
    let mut near = system.slot();
    system.save(&mut near).unwrap();
    // A media failure can roll back a part that already issued a transfer.
    // The trace must end exactly where a clean run to the cut would end.
    let mut prefix = Vec::new();
    assert_eq!(
        system.run_pippin_observed(&mut Play, cut, &mut recovery, &mut (), &mut prefix),
        RunOutcome::Reached(cut)
    );
    assert!(!prefix.is_empty());
    system.load(&mut near).unwrap();
    let mut events = Vec::new();
    assert_eq!(
        system.run_pippin_observed(&mut Play, end, &mut recovery, &mut (), &mut events),
        fault
    );
    assert_eq!(events, prefix);
    assert_eq!(hash(&mut system), state);
    let mut failed = false;
    for target in clock - 7..clock + 8 {
        system.load(&mut near).unwrap();
        let outcome = system.run_until(&mut Play, at(target), &mut recovery);
        if outcome == fault {
            failed = true;
            assert_eq!(hash(&mut system), state);
        } else {
            assert!(!failed);
            assert_eq!(outcome, RunOutcome::Reached(at(target)));
        }
    }
    assert!(failed);

    lost.store(false, Ordering::Relaxed);
    system.load(&mut stopped).unwrap();
    run_to(&mut system, HAS_READ);
    assert_eq!(hash(&mut system), expected);
}

#[test]
fn a_state_keeps_the_tray_and_belongs_to_its_discs() {
    let power_on = |marks: &[u8]| {
        let launch = Launch {
            discs: set(marks.iter().map(|mark| disc(*mark)).collect()),
            ..Program::new().word(LOOP).launch()
        };
        Pippin::power_on(launch, NonZeroU64::MIN).unwrap()
    };
    let mut system = power_on(&[0x40, 0x80]);
    run_to(&mut system, 100);
    for action in [LidAction::Open, LidAction::Insert(1)] {
        assert_eq!(system.pippin_move_tray(action), Ok(Ok(())));
    }
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.pippin_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.pippin_save_file(&mut file, &mut scratch).unwrap();
    let mut directory = Directory::new(entries + 2);

    let mut same = power_on(&[0x40, 0x80]);
    same.pippin_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(same.pippin_tray(), system.pippin_tray());
    assert_eq!(hash(&mut same), hash(&mut system));
    for marks in [&[0x40][..], &[0x40, 0x90], &[0x80, 0x40]] {
        let mut other = power_on(marks);
        let loaded = other.pippin_load_file(&file[..length], &mut scratch, &mut directory);
        assert!(loaded.is_err(), "{marks:x?}");
    }

    let tray = Tray {
        open: false,
        disc: Some(1),
    };
    assert!(tray.is_valid(2) && !tray.is_valid(1));
}

/// Level of each sector of the disc of [`playing`].
const LEVELS: [[i16; 2]; 2] = [[0x1000, -0x800], [0x3000, 0x2000]];

/// A console that plays a disc, about 100,000 core clocks before the second
/// sector, with the switch that makes the disc unreadable and the present
/// core clock.
fn playing() -> (System<Pippin>, Arc<AtomicBool>, u64) {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: false,
    };
    let sector = |frame: usize| {
        let [left, right] = LEVELS[usize::from(frame > 150)].map(i16::to_le_bytes);
        let mut raw = [0; 2352];
        for bytes in raw.chunks_exact_mut(4) {
            bytes.copy_from_slice(&[left[0], left[1], right[0], right[1]]);
        }
        CdSector {
            raw,
            subcode: [0; 96],
        }
    };
    let image = CdMedia::new(Box::new([track]), 153)
        .and_then(|disc| disc.with_sectors((0..153).map(sector).collect()))
        .unwrap();
    // PLAY AUDIO of three sectors.
    let play = [0x45, 0, 0, 0, 0, 0, 0, 0, 3, 0];
    let program = busy(&[(&TEST_UNIT_READY, STATUS), (&play, STATUS)]);
    let (mut system, lost) = with_loose(&program, &image);
    run_to(&mut system, SEEKS);
    let access = system.access(&owner::KEY).admit(|machine| {
        let disc = &mut machine.board.disc;
        assert_eq!(disc.drive.view().audio, Audio::Playing);
        while disc.drive.output() == [0; 2] {
            let clocks = disc.drive.clocks_to_event().unwrap();
            disc.drive.run(clocks, disc.discs.disc(0)).unwrap();
        }
        let clocks = disc.drive.clocks_to_event().unwrap() - 26_000;
        disc.drive.run(clocks, disc.discs.disc(0)).unwrap();
        disc.plan();
        Ok::<_, top_state::StateError>(())
    });
    access.unwrap();
    (system, lost, SEEKS)
}

fn listen(
    system: &mut System<Pippin>,
    clock: u64,
    frames: &mut Frames,
) -> RunOutcome<core::convert::Infallible> {
    let mut recovery = system.slot();
    let end = Time::pippin(clock * PippinTimebase::CORE_CLOCK);
    system.run_pippin_with_output(&mut Play, end, &mut recovery, frames)
}

#[test]
fn the_sound_of_a_disc_reaches_the_host() {
    let (mut system, lost, from) = playing();
    // The filter to the host has a window of 48 samples, 72,000 clocks.
    let end = from + 190_000;
    let mut start = system.slot();
    system.save(&mut start).unwrap();
    let mut whole = Frames::default();
    listen(&mut system, from + 90_000, &mut whole);
    assert_eq!(whole.0.last(), Some(&LEVELS[0]));
    listen(&mut system, end, &mut whole);
    assert_eq!(whole.0.last(), Some(&LEVELS[1]));
    let expected = hash(&mut system);

    // Cuts and restored states change nothing.
    let mut kept = system.slot();
    system.load(&mut start).unwrap();
    let mut parts = Frames::default();
    let mut clock = from;
    while clock < end {
        clock = (clock + 1 + clock * 5 % 3_483).min(end);
        listen(&mut system, clock, &mut parts);
        system.save(&mut kept).unwrap();
        system.load(&mut start).unwrap();
        system.load(&mut kept).unwrap();
    }
    assert_eq!(parts.0, whole.0);
    assert_eq!(hash(&mut system), expected);

    // The second sector cannot be read at first.
    system.load(&mut start).unwrap();
    lost.store(true, Ordering::Relaxed);
    let mut heard = Frames::default();
    let outcome = listen(&mut system, end, &mut heard);
    let RunOutcome::MediaFault { cut, fault } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(fault.frame, 151);
    let frames = cut.edge.div_ceil(PippinTimebase::HOST_SAMPLE);
    assert_eq!(heard.0.len() as u64, frames);
    lost.store(false, Ordering::Relaxed);
    listen(&mut system, end, &mut heard);
    assert_eq!(heard.0, whole.0);
    assert_eq!(hash(&mut system), expected);
}
