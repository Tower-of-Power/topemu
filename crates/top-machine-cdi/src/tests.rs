// SPDX-License-Identifier: MPL-2.0
//! The board with a plain 68000 or a scripted master in the processor's
//! place, running programs assembled here by hand and put in the ROM
//! socket.

extern crate alloc;

use alloc::{vec, vec::Vec};

use top_bus::{
    Access, Bus, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, Received, SampleAt, Size,
    Stop,
};
use top_cdi::{firmware::SYSTEM_ROM_BYTES, timing::Standard};
use top_core::{Execution, Play};
use top_m68000::{Inputs, M68000};
use top_mcd212::{beam::Line, regs::Channel};
use top_scc68070::frame::{self, LongFrame};
use top_state::{MemBlock, Stateful};
use top_time::{CdiStandard, CdiTimebase, Time};

use super::*;
use crate::board::{RESET_CLOCKS, UART_TICKS};

pub(crate) const HZ50: Config = Config {
    standard: CdiStandard::Hz50,
};
pub(crate) const HZ60: Config = Config {
    standard: CdiStandard::Hz60,
};
pub(crate) const CLOCK: u64 = 28_224;
pub(crate) const LINE: u64 = 27_095_040;
const SECOND: u64 = CdiTimebase::TICKS_PER_SECOND;

/// Program start in the ROM, after the two reset vectors.
const START: usize = 8;
const ROM: u32 = 0x0040_0000;
pub(crate) const CDIC: u32 = 0x0030_0000;
pub(crate) const SLAVE: u32 = 0x0031_0000;
pub(crate) const CSR1: u32 = 0x004f_fff0;
pub(crate) const DCR1: u32 = 0x004f_fff2;
/// DCR1 bit of a 30 MHz crystal.
pub(crate) const CF: u32 = 0x4000;
const VSR1: u32 = 0x004f_fff4;
const DDR1: u32 = 0x004f_fff8;
const DCP1: u32 = 0x004f_fffa;
const CSR2: u32 = 0x004f_ffe0;
const DCR2: u32 = 0x004f_ffe2;
const NOWHERE: u32 = 0x0060_0000;

/// Lines and faults that the board reported.
#[derive(Default)]
pub(crate) struct Seen {
    pub(crate) lines: Vec<(u64, Line, Vec<u32>)>,
    faults: Vec<(u64, u32)>,
    reruns: Vec<(u32, u16)>,
    pub(crate) sound: Vec<[i16; 2]>,
}

impl Sink for Seen {
    fn line(&mut self, line: &ScanLine<'_>) {
        self.lines.push((line.tick, line.line, line.pixels.into()));
    }

    fn mmu_fault(&mut self, tick: u64, address: u32) {
        self.faults.push((tick, address));
    }

    fn refused_rerun(&mut self, _: u64, pc: u32, special: u16) {
        self.reruns.push((pc, special));
    }

    fn sound(&mut self, first: u64, frames: &[[i16; 2]]) {
        let first = usize::try_from(first).unwrap();
        self.sound.resize(first, [0; 2]);
        self.sound.extend_from_slice(frames);
    }
}

// Programs

#[derive(Default)]
pub(crate) struct Asm(Vec<u16>);

impl Asm {
    pub(crate) fn words(mut self, words: &[u16]) -> Self {
        self.0.extend_from_slice(words);
        self
    }

    pub(crate) fn long(self, value: u32) -> Self {
        let [a, b, c, d] = value.to_be_bytes();
        self.words(&[u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])])
    }

    pub(crate) fn move_word(self, value: u16, to: u32) -> Self {
        self.words(&[0x33fc, value]).long(to)
    }

    pub(crate) fn move_byte(self, value: u8, to: u32) -> Self {
        self.words(&[0x13fc, value.into()]).long(to)
    }

    pub(crate) fn move_long(self, value: u32, to: u32) -> Self {
        self.words(&[0x23fc]).long(value).long(to)
    }

    fn copy_byte(self, from: u32, to: u32) -> Self {
        self.words(&[0x13f9]).long(from).long(to)
    }

    pub(crate) fn spin(self) -> Self {
        self.words(&[0x60fe])
    }

    /// Address of the next instruction.
    pub(crate) fn here(&self) -> u32 {
        ROM + u32::try_from(START + 2 * self.0.len()).unwrap()
    }

    pub(crate) fn rom(self) -> Vec<u8> {
        let mut rom = vec![0; SYSTEM_ROM_BYTES];
        rom[..4].copy_from_slice(&0x0000_8000_u32.to_be_bytes());
        rom[4..8].copy_from_slice(&(ROM + u32::try_from(START).unwrap()).to_be_bytes());
        for (cell, word) in rom[START..].chunks_exact_mut(2).zip(self.0) {
            cell.copy_from_slice(&word.to_be_bytes());
        }
        rom
    }
}

fn board(config: Config, rom: Vec<u8>) -> Board {
    Board::new(config, Some(rom.into())).unwrap()
}

pub(crate) fn run<S: Sink>(
    board: &mut Board,
    master: &mut impl Master<Inputs = Inputs>,
    from: u64,
    to: u64,
    sink: &mut S,
) {
    let mut play = Play;
    let mut exec = Execution::new_reference(&mut play, Time::cdi(to), resource_table());
    advance(board, master, &mut exec, from, sink).unwrap();
}

pub(crate) fn processor(config: Config) -> M68000 {
    M68000::power_on(machine::processor(config), machine::REGISTERS, 0)
}

fn word(board: &Board, address: usize) -> u16 {
    let bytes = board.dram(Channel::One);
    u16::from_be_bytes([bytes[address], bytes[address + 1]])
}

/// A bus master that makes one cycle after another.
pub(crate) struct Script {
    ops: Vec<CycleReq>,
    done: Vec<Done>,
    now: u64,
    waiting: bool,
    ipl: Received,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Done {
    pub(crate) grant: u64,
    pub(crate) end: u64,
    pub(crate) data: u32,
    pub(crate) status: CycleStatus,
}

const fn op(kind: CycleKind, addr: u32, size: Size, data: u32) -> CycleReq {
    CycleReq {
        master: CPU,
        seq: 0,
        kind,
        addr,
        size,
        data,
        request: Time::cdi(0),
        fc: 5,
        refresh: None,
        extra_clocks: 0,
    }
}

pub(crate) const fn read(addr: u32) -> CycleReq {
    op(CycleKind::Read, addr, Size::Word, 0)
}

pub(crate) const fn read_byte(addr: u32) -> CycleReq {
    op(CycleKind::Read, addr, Size::Byte, 0)
}

pub(crate) const fn write(addr: u32, data: u32) -> CycleReq {
    op(CycleKind::Write, addr, Size::Word, data)
}

pub(crate) const fn write_byte(addr: u32, data: u32) -> CycleReq {
    op(CycleKind::Write, addr, Size::Byte, data)
}

pub(crate) const fn iack(level: u32) -> CycleReq {
    op(CycleKind::Iack, 0xff_fff1 | (level << 1), Size::Byte, 0)
}

impl Script {
    pub(crate) fn new(now: u64, ops: &[CycleReq]) -> Self {
        Self {
            ops: ops.into(),
            done: Vec::new(),
            now,
            waiting: false,
            ipl: Received::default(),
        }
    }

    fn request(&self) -> Option<CycleReq> {
        let index = self.done.len();
        self.ops.get(index).map(|op| CycleReq {
            seq: u32::try_from(index).unwrap(),
            request: Time::cdi(self.now),
            ..*op
        })
    }
}

impl Master for Script {
    type Inputs = Inputs;

    fn now(&self) -> u64 {
        self.now
    }

    fn run<B: Bus>(&mut self, bus: &mut B, inputs: &Inputs, _: Limit) -> Stop {
        self.ipl = inputs.ipl;
        if self.waiting {
            let Finish::Done(cycle) = bus.finish(CPU, u32::try_from(self.done.len()).unwrap())
            else {
                return Stop::Blocked;
            };
            self.waiting = false;
            self.done.push(Done {
                grant: cycle.grant,
                end: cycle.end,
                data: cycle.data,
                status: cycle.status,
            });
        }
        let Some(request) = self.request() else {
            return Stop::Dormant;
        };
        let Access::Granted(timing) = bus.cycle(&request) else {
            return Stop::Blocked;
        };
        assert_eq!(timing.sample, SampleAt::None);
        self.waiting = true;
        // The request keeps its tick: the end is only where to go on.
        self.now = timing.end.unwrap_or(self.now);
        Stop::Bound
    }

    fn skip_to(&mut self, edge: u64) {
        self.now = edge;
    }
}

/// Lets the boot overlay pass, then makes these cycles from tick `from`.
pub(crate) fn script(
    board: &mut Board,
    from: u64,
    to: u64,
    ops: &[CycleReq],
    sink: &mut Seen,
) -> Vec<Done> {
    let mut script = Script::new(from, ops);
    run(board, &mut script, from, to, sink);
    assert_eq!(script.done.len(), ops.len(), "a cycle did not end");
    script.done
}

/// A board past its reset reads, at the start of the second line. The video
/// chip counts lines for a 28 MHz crystal until DCR1 tells it about this one.
pub(crate) fn settled(config: Config) -> Board {
    let mut board = board(config, Asm::default().rom());
    let line = CdiTimebase::new(config.standard).line();
    let ops = [read(0), read(0), read(0), read(0), write(DCR1, CF)];
    script(&mut board, 0, line, &ops, &mut Seen::default());
    board
}

// Time

#[test]
fn the_grid_agrees_with_the_chips() {
    for (config, standard) in [(HZ50, Standard::Hz50), (HZ60, Standard::Hz60)] {
        let grid = CdiTimebase::new(config.standard);
        let (hz, over) = standard.crystal_hz();
        assert_eq!(grid.video_crystal() * hz, SECOND * over);
        let (hz, over) = standard.cpu_hz();
        assert_eq!(grid.processor_clock() * hz, SECOND * over);
        let crystals = |clocks: u32| u64::from(clocks) * grid.video_crystal();
        assert_eq!(
            grid.timer_tick(),
            crystals(top_scc68070::timing::OSC_PER_TIMER_TICK)
        );
        assert_eq!(
            grid.line(),
            crystals(top_cdi::timing::CRYSTAL_PERIODS_PER_LINE)
        );
    }
    let sectors = u64::from(top_cdi::timing::SECTORS_PER_SECOND);
    assert_eq!(CdiTimebase::DISC_SECTOR * sectors, SECOND);
    let samples = u64::from(top_cdi::timing::AUDIO_HZ);
    assert_eq!(CdiTimebase::AUDIO_SAMPLE * samples, SECOND);
    // 4.9152 MHz has sixteen edges in this many ticks.
    assert_eq!(UART_TICKS * 4_915_200, SECOND * 16);
}

#[test]
fn a_second_has_75_sectors_and_one_calendar_second() {
    for config in [HZ50, HZ60] {
        let mut board = settled(config);
        let line = CdiTimebase::new(config.standard).line();
        // The calendar's oscillator is stopped as shipped.
        script(
            &mut board,
            line,
            2 * line,
            &[write_byte(0x32_3ff2, 0)],
            &mut Seen::default(),
        );
        let mut seen = Seen::default();
        script(&mut board, 2 * line, SECOND, &[], &mut seen);
        assert_eq!(board.wires.at.sector, 74);
        assert_eq!(board.battery().counters().seconds, 0);
        script(&mut board, SECOND, SECOND + 1, &[], &mut seen);
        assert_eq!(board.wires.at.sector, 75);
        assert_eq!(board.battery().counters().seconds, 1);
        // Lines without interlace, from the third one on.
        assert_eq!(seen.lines.len() as u64, SECOND / line - 1);
    }
}

// Addresses and cycle lengths

#[test]
fn the_first_four_word_reads_come_from_the_rom() {
    let rom = Asm::default().words(&[0x1234]).rom();
    let mut board = board(HZ50, rom);
    let reads = [read(0), read(2), read(4), read(6), read(6)];
    let done = script(&mut board, 0, LINE, &reads, &mut Seen::default());
    let data: Vec<_> = done.iter().map(|cycle| cycle.data).collect();
    assert_eq!(data, [0x0000, 0x8000, 0x0040, 0x0008, 0x0000]);
}

#[test]
fn a_launch_needs_a_whole_system_rom() {
    assert_eq!(Board::new(HZ50, None).err(), Some(LaunchError::NoSystemRom));
    let short: alloc::sync::Arc<[u8]> = vec![0; 512].into();
    assert_eq!(
        Board::new(HZ50, Some(short)).err(),
        Some(LaunchError::SystemRomSize(512))
    );
}

#[test]
fn each_device_sets_the_length_of_its_cycles() {
    let mut board = settled(HZ50);
    // Away from the refresh at the start of the line, with the display off.
    let from = LINE + 200 * CLOCK;
    let ops = [
        read(0x1000),
        read(ROM),
        read(CDIC),
        read_byte(SLAVE + 1),
        read(0x8000_1000),
        write(CSR1, 0x0009),
        read(ROM),
        read(NOWHERE),
        read_byte(CSR2 + 1),
        // Turn the MMU on: every segment is then missing.
        write_byte(0x8000_8001, 0x80),
        read(0x1000),
        read(0x8000_1000),
    ];
    let mut seen = Seen::default();
    let done = script(&mut board, from, 3 * LINE, &ops, &mut seen);
    let clocks: Vec<_> = done
        .iter()
        .map(|cycle| (cycle.end - cycle.grant) / CLOCK)
        .collect();
    assert_eq!(clocks, [6, 6, 4, 4, 4, 4, 4, 964, 4, 4, 5, 4]);
    let failed: Vec<_> = done
        .iter()
        .zip(0..)
        .filter(|(cycle, _)| cycle.status == CycleStatus::BusError)
        .map(|(cycle, index)| (index, cycle.data))
        .collect();
    // The second one was raised by the MMU, which bit 0 tells.
    assert_eq!(failed, [(7, 0), (10, 1)]);
    assert_eq!(done[8].data & 1, 1, "the bus error flag");
    assert_eq!(seen.faults, [(done[10].grant, 0x1000)]);
}

#[test]
fn an_access_that_nobody_ends_holds_the_processor_until_a_reset() {
    let mut board = settled(HZ50);
    let mut master = Script::new(LINE, &[read(NOWHERE)]);
    run(&mut board, &mut master, LINE, SECOND / 10, &mut ());
    assert!(master.done.is_empty());

    let program = Asm::default()
        .words(&[0x5279])
        .long(0x2000)
        .copy_byte(NOWHERE, 0x3000)
        .spin();
    let mut board = self::board(HZ50, program.rom());
    let mut cpu = processor(HZ50);
    run(&mut board, &mut cpu, 0, 9 * LINE, &mut ());
    assert_eq!(word(&board, 0x2000), 1);
    // The cut is not on a clock edge.
    board.reset(9 * LINE + 5);
    run(&mut board, &mut cpu, 9 * LINE + 5, 18 * LINE, &mut ());
    assert_eq!(word(&board, 0x2000), 2);
}

#[test]
fn devices_answer_on_their_half_of_the_bus() {
    let mut board = settled(HZ50);
    let ops = [
        write(0x32_0010, 0x5a33),
        read(0x32_0010),
        read_byte(0x32_0011),
        write_byte(CDIC + 0x101, 0x77),
        write_byte(CDIC + 0x100, 0x66),
        read(CDIC + 0x100),
        write_byte(0x20_0005, 0x12),
        read(0x20_0004),
        read(ROM + 0x8_0000),
        write(ROM, 0x9999),
        read(ROM + 2),
    ];
    let done = script(&mut board, LINE, 2 * LINE, &ops, &mut Seen::default());
    let data = |index: usize| done[index].data;
    assert_eq!((data(1), data(2)), (0x5aff, 0xff));
    assert_eq!(data(5), 0x6677);
    assert_eq!(data(7), 0x0012);
    assert_eq!(board.dram(Channel::Two)[5], 0x12);
    assert_eq!(data(8), 0xffff);
    assert_eq!(data(10), 0x8000);
}

#[test]
fn a_byte_write_to_a_video_register_keeps_the_other_half() {
    let mut board = settled(HZ50);
    let ops = [
        write(DCP1, 0x1234),
        write_byte(DCP1, 0x56),
        write(VSR1, 0x1234),
        write_byte(VSR1 + 1, 0x56),
        write_byte(DCR1 + 1, 0x15),
    ];
    script(&mut board, LINE, 2 * LINE, &ops, &mut Seen::default());
    let registers = board.video().state().channel(Channel::One);
    assert_eq!(registers.dcp, 0x5634);
    assert_eq!(registers.vsr, 0x1256);
    assert_eq!(u32::from(registers.dcr), CF | 0x15);
}

// Interrupts

#[test]
fn a_timer_request_is_seen_on_its_own_tick() {
    let mut board = settled(HZ50);
    // Level 3 for timer 0, which counts up from FFFE.
    let ops = [write_byte(0x8000_2045, 0x03), write(0x8000_2024, 0xfffe)];
    script(
        &mut board,
        LINE,
        LINE + 20 * CLOCK,
        &ops,
        &mut Seen::default(),
    );
    let tick = LINE + 2 * 96 * CLOCK;
    let mut master = Script::new(LINE + 20 * CLOCK, &[]);
    run(&mut board, &mut master, LINE + 20 * CLOCK, tick, &mut ());
    assert_eq!(board.wires.ipl.level, 0);
    run(&mut board, &mut master, tick, tick + 1, &mut ());
    assert_eq!(board.wires.ipl.level, 3);
    assert_eq!((master.ipl.level, master.ipl.since), (3, tick));
    // The acknowledge takes the request away; the next one is spurious.
    let from = tick + CLOCK;
    let done = script(
        &mut board,
        from,
        from + 20 * CLOCK,
        &[iack(3), iack(3)],
        &mut Seen::default(),
    );
    assert_eq!((done[0].data, done[0].status), (59, CycleStatus::Ok));
    assert_eq!(done[1].status, CycleStatus::BusError);
    assert_eq!(board.wires.ipl.level, 0);
}

#[test]
fn the_disc_interface_gives_its_own_vector() {
    let mut board = settled(HZ50);
    let ops = [
        write(CDIC + 0x3ffc, 0x0080),
        write(CDIC + 0x3ff4, 0x8000),
        iack(4),
        read(CDIC + 0x3ff4),
        iack(4),
    ];
    let done = script(&mut board, LINE, 2 * LINE, &ops, &mut Seen::default());
    assert_eq!((done[2].data, done[2].status), (0x80, CycleStatus::Ok));
    assert_eq!(done[4].status, CycleStatus::BusError);
}

#[test]
fn a_stopped_processor_wakes_for_the_slave() {
    // Ask for the revision, sleep, and store the three answers.
    let program = Asm::default();
    let handler = program.here() + 0x100;
    let mut program = program
        .move_long(handler, 4 * 26)
        .move_byte(0xf0, SLAVE + 7)
        .words(&[0x4e72, 0x2000])
        .move_word(0xcafe, 0x2004)
        .spin();
    while program.here() != handler {
        program = program.words(&[0x4e71]);
    }
    let program = program
        .copy_byte(SLAVE + 5, 0x2000)
        .copy_byte(SLAVE + 5, 0x2001)
        .copy_byte(SLAVE + 5, 0x2002)
        .words(&[0x4e73]);
    let mut board = board(HZ50, program.rom());
    let mut cpu = processor(HZ50);
    // The answer comes on the next period of the SLAVE, 100 us.
    run(&mut board, &mut cpu, 0, SECOND / 10_000, &mut ());
    assert_eq!(word(&board, 0x2000), 0);
    run(
        &mut board,
        &mut cpu,
        SECOND / 10_000,
        SECOND / 2_000,
        &mut (),
    );
    assert_eq!(board.dram(Channel::One)[0x2000..0x2003], [0xf0, 0x20, 0x20]);
    assert_eq!(word(&board, 0x2004), 0xcafe);
}

#[test]
fn the_slave_can_reset_the_board() {
    let program = Asm::default()
        .words(&[0x5279])
        .long(0x2000)
        .move_byte(0x82, SLAVE + 5)
        .words(&[0x0c79, 2])
        .long(0x2000)
        // Skip the request the second time.
        .words(&[0x6708])
        .move_byte(0x8a, SLAVE + 5)
        .spin();
    let mut board = board(HZ50, program.rom());
    let mut cpu = processor(HZ50);
    run(&mut board, &mut cpu, 0, 10 * LINE, &mut ());
    assert_eq!(word(&board, 0x2000), 2);
    assert!(board.attenuator().muted);
    let reset = board.wires.reset;
    assert_eq!((reset.level, reset.edge_id), (0, 1));
    assert_eq!(reset.released, Some(reset.since + RESET_CLOCKS * CLOCK));
}

#[test]
fn reset_instruction_resets_on_chip_devices_and_keeps_dram() {
    let program = Asm::default()
        .move_word(0xbeef, 0x2000)
        .move_byte(0xff, 0x2006)
        .move_word(0xffff, 0x2008)
        .move_byte(0x03, 0x8000_2045)
        .move_word(0x1234, 0x8000_2022)
        // Read both back before RESET so we know the writes reached the chip.
        .copy_byte(0x8000_2045, 0x2002)
        .words(&[0x33f9])
        .long(0x8000_2022)
        .long(0x2004)
        // RESET
        .words(&[0x4e70])
        // Read both back after RESET.
        .copy_byte(0x8000_2045, 0x2006)
        .words(&[0x33f9])
        .long(0x8000_2022)
        .long(0x2008)
        .spin();
    let mut board = board(HZ50, program.rom());
    let mut cpu = machine::Processor::power_on(machine::processor(HZ50), machine::REGISTERS, 0);
    run(&mut board, &mut cpu, 0, 2 * LINE, &mut ());
    assert_eq!(word(&board, 0x2000), 0xbeef);
    assert_eq!(board.dram(Channel::One)[0x2002], 0x03);
    assert_eq!(word(&board, 0x2004), 0x1234);
    assert_eq!(board.dram(Channel::One)[0x2006], 0x00);
    assert_eq!(word(&board, 0x2008), 0x0000);
}

#[test]
fn a_bus_error_reaches_the_handler() {
    let program = Asm::default();
    let handler = program.here() + 0x100;
    let mut program = program
        .move_long(handler, 8)
        .move_word(1, CSR1)
        .move_word(0x1111, NOWHERE)
        .spin();
    while program.here() != handler {
        program = program.words(&[0x4e71]);
    }
    let program = program.move_word(0xbeef, 0x2000).spin();
    let mut board = board(HZ50, program.rom());
    let mut cpu = processor(HZ50);
    run(&mut board, &mut cpu, 0, 4 * LINE, &mut ());
    assert_eq!(word(&board, 0x2000), 0xbeef);
}

/// Where the MMU has no segment and the bus no device.
const REFUSED: u32 = 0x00a0_0000;

/// Turns the MMU on. Segments 0 and 2 stay where they are, and segment 3 shows
/// the first DRAM bank again.
fn translated(mut program: Asm) -> Asm {
    for (descriptor, (segment, base)) in (0..).zip([(0, 0), (2, 0x1000), (3, 0)]) {
        let at = 0x8000_8040 + 8 * descriptor;
        program = program
            .move_long(0x3800_07ff, at)
            .move_long((0x80 | segment << 4) << 16 | base, at + 4);
    }
    program.move_byte(0x80, 0x8000_8001)
}

/// Reads [`REFUSED`] with a handler that sets these bits of the special
/// status word and returns.
fn return_from_a_refused_read(mmu: bool, bits: u16) {
    let program = Asm::default().words(&[0x6010]);
    // The handler of the bus error, then the one of the format error.
    let handler = program.here();
    let program = program.words(&[0x006f, bits, 8, 0x4e73]);
    let format_error = program.here();
    let program = program.words(&[0x31fc, 0xbad0, 0x2002, 0x60fe]);
    let program = program
        .move_long(handler, 8)
        .move_long(format_error, 0x38)
        .move_word(1, CSR1);
    let program = if mmu {
        // The stack is in the segment that is somewhere else.
        translated(program).words(&[0x2e7c]).long(0x0060_8000)
    } else {
        program
    };
    // MOVE.W REFUSED,D0
    let program = program.words(&[0x3039]).long(REFUSED);
    let next = program.here();
    let program = program.words(&[0x4e71; 3]).move_word(0x600d, 0x2000).spin();

    let mut board = board(HZ50, program.rom());
    let mut cpu = machine::Processor::power_on(machine::processor(HZ50), machine::REGISTERS, 0);
    let mut seen = Seen::default();
    run(&mut board, &mut cpu, 0, 6 * LINE, &mut seen);

    let special = frame::SSW_DF | frame::SSW_RW | 5 | if mmu { frame::SSW_BM } else { 0 } | bits;
    let expected = LongFrame {
        // The last MOVE that sets flags wrote $80 to turn the MMU on.
        sr: if mmu { 0x2708 } else { 0x2700 },
        pc: next,
        vector: frame::VECTOR_BUS_ERROR,
        ssw: special,
        fault_address: REFUSED,
        ir: 0x3039,
        irc: 0x4e71,
        ..LongFrame::default()
    };
    let bottom = 0x8000 - frame::LONG_FRAME_BYTES as usize;
    let stacked: [u16; 17] = core::array::from_fn(|index| word(&board, bottom + 2 * index));
    assert_eq!(stacked, expected.words());
    assert_eq!(seen.faults.len(), usize::from(mmu));
    let results = [word(&board, 0x2000), word(&board, 0x2002)];
    if expected.reruns() {
        assert_eq!(results, [0, 0xbad0]);
        assert_eq!(seen.reruns, [(handler + 6, special)]);
    } else {
        assert_eq!(results, [0x600d, 0]);
        assert_eq!(seen.reruns, []);
    }
}

#[test]
fn only_a_return_that_asks_for_a_rerun_is_reported() {
    for mmu in [false, true] {
        return_from_a_refused_read(mmu, frame::SSW_RR);
        return_from_a_refused_read(mmu, 0);
    }
}

#[test]
fn the_slave_reports_a_pointing_device_in_either_port() {
    let byte = board::POLL_PERIOD;
    for port in [PointerPort::One, PointerPort::Two] {
        let mut board = settled(HZ50);
        board.move_pointer(port, 9, 9, [true, true]);
        assert_eq!(*board.pointer(port), board::Pointer::UNPLUGGED);
        board.connect_pointer(port, true);
        board.move_pointer(port, 5, -3, [true, false]);
        board.move_pointer(port, 4, 9, [true, false]);
        // Byte 1 asserts RTS, byte 2 transfers ID 'M', bytes 3..5 transfer the 3-byte packet.
        script(&mut board, LINE, 5 * byte, &[], &mut Seen::default());
        assert_eq!(
            board.pointer(port).link.detected_class(),
            Some(DeviceClass::Relative)
        );
        assert!(!board.slave.messages.interrupt());
        let from = 5 * byte + LINE;
        script(&mut board, 5 * byte, from, &[], &mut Seen::default());
        assert_eq!(board.slave.messages.pointer(), (9, 6));
        assert_eq!(board.wires.ipl.level, 2);
        let ops = [read_byte(SLAVE + 1), iack(2)];
        let aligned = board.align(from);
        let done = script(&mut board, aligned, from + LINE, &ops, &mut Seen::default());
        assert_eq!(done[0].data, 0x18);
        assert_eq!(done[1].status, CycleStatus::BusError);
    }
}

// DMA

/// Programs the memory side of DMA channel 1 without starting it.
fn channel_setup(control: u32, operation: u32, count: u32, address: u32) -> [CycleReq; 5] {
    [
        write_byte(0x8000_4004, control),
        write_byte(0x8000_4005, operation),
        write(0x8000_400a, count),
        write(0x8000_400c, address >> 16),
        write(0x8000_400e, address & 0xffff),
    ]
}

/// Points DMA channel 1 at DRAM and starts it, then writes DMACTL.
fn copy(control: u32, to_memory: bool, words: u32, chip: u32) -> Vec<CycleReq> {
    let operation = if to_memory { 0x90 } else { 0x10 };
    let mut ops = channel_setup(control, operation, words, 0x4000).to_vec();
    ops.extend([write_byte(0x8000_4007, 0x8b), write(CDIC + 0x3ff8, chip)]);
    ops
}

#[test]
fn dma_moves_words_between_the_disc_interface_and_memory() {
    let from = LINE + 200 * CLOCK;
    for (control, gaps) in [(0x00, 0), (0x80, 1)] {
        let mut board = settled(HZ50);
        let mut ops: Vec<_> = (0..4)
            .map(|index| write(CDIC + 0x100 + 2 * index, 0x1100 * (index + 1)))
            .collect();
        ops.extend(copy(control, true, 4, 0x0100));
        ops.extend([read(CDIC); 4]);
        let done = script(&mut board, from, 3 * LINE, &ops, &mut Seen::default());
        assert_eq!(
            board.dram(Channel::One)[0x4000..0x4008],
            [0x11, 0, 0x22, 0, 0x33, 0, 0x44, 0]
        );
        let channel = &board.on_chip().dma[0];
        assert!(!channel.active());
        assert_eq!(
            (channel.transfer_count(), channel.memory_address()),
            (0, 0x4008)
        );
        assert_eq!(board.wires.ipl.level, 3);
        // Clocks between one cycle of the processor and the next.
        let waits: Vec<_> = done[10..]
            .windows(2)
            .map(|pair| (pair[1].grant - pair[0].end) / CLOCK)
            .collect();
        let expected = if gaps == 0 { [24, 0, 0, 0] } else { [6; 4] };
        assert_eq!(waits, expected);
    }
}

#[test]
fn dma_also_fills_the_sound_buffers() {
    let mut board = settled(HZ50);
    let mut ops = vec![write(0x4000, 0xabcd), write(0x4002, 0x1234)];
    ops.extend(copy(0, false, 2, 0x2800));
    script(&mut board, LINE, 3 * LINE, &ops, &mut Seen::default());
    assert_eq!(board.disc_interface().memory_word(0x2800), 0xabcd);
    assert_eq!(board.disc_interface().memory_word(0x2802), 0x1234);
}

#[test]
fn cdic_flags_take_priority_over_dma_completion_at_the_same_level() {
    // IN4 wins over on-chip level 4 (SCC68070 §9). The device side
    // walks RAM under ABUF and XBUF without servicing either (U-4642).
    let mut board = settled(HZ50);
    board.cdic.set_memory_word(0x3ff4, 0x1122);
    board.cdic.set_memory_word(0x3ff6, 0x3344);
    let mut setup = vec![
        write(CDIC + 0x3ff4, 0x80ab),
        write(CDIC + 0x3ff6, 0x80cd),
        write(CDIC + 0x3ffc, 0x1281),
    ];
    setup.extend(channel_setup(0, 0x90, 2, 0x4000));
    setup.extend([write_byte(0x8000_4007, 0x8c), write(CDIC + 0x3ff8, 0x3ff4)]);
    script(&mut board, LINE, 2 * LINE, &setup, &mut Seen::default());
    assert_eq!(
        &board.dram(Channel::One)[0x4000..0x4004],
        [0x11, 0x22, 0x33, 0x44]
    );
    assert_eq!(board.wires.ipl.level, 4);
    let since = board.wires.ipl.since;
    let service = [
        read(CDIC + 0x3ffc),
        iack(4),
        read_byte(CDIC + 0x3ff5),
        write_byte(CDIC + 0x3ffd, 0x82),
        iack(4),
        read_byte(CDIC + 0x3ff6),
        iack(4),
        iack(4),
    ];
    let done = script(
        &mut board,
        2 * LINE,
        3 * LINE,
        &service,
        &mut Seen::default(),
    );
    assert_eq!(
        done.iter().map(|cycle| cycle.data).collect::<Vec<_>>(),
        [0, 0x81, 0xab, 0x82, 0x82, 0x80, 60, 60]
    );
    assert_eq!((board.wires.ipl.level, board.wires.ipl.since), (4, since));
    assert!(!board.cdic.interrupt());
    let clear = [write_byte(0x8000_4000, 0x80), iack(4)];
    let done = script(&mut board, 3 * LINE, 4 * LINE, &clear, &mut Seen::default());
    assert_eq!(done[1].status, CycleStatus::BusError);
    assert_eq!(board.wires.ipl.level, 0);
}

#[test]
fn abort_between_stolen_cycles_requires_a_fresh_cdic_request() {
    let mut board = settled(HZ50);
    board.cdic.set_memory_word(0x100, 0x1122);
    board.cdic.set_memory_word(0x102, 0x3344);
    board.cdic.set_memory_word(0x200, 0x5566);
    let mut ops = copy(0x80, true, 2, 0x100);
    ops.extend([
        write_byte(0x8000_4007, 0x1b), // abort, keep level 3 enabled
        read(0x8000_4000),
        iack(3),
        write_byte(0x8000_4000, 0x90), // clear complete and error
        write_byte(0x8000_4007, 0x8b), // start again
    ]);
    let done = script(&mut board, LINE, 2 * LINE, &ops, &mut Seen::default());
    assert_eq!(done[8].data, 0x9011);
    assert_eq!(done[9].data, 59);
    assert_eq!(board.wires.ipl.level, 0);
    assert_eq!(board.wires.dma_request, None);
    assert!(board.chip.dma[0].active());
    assert_eq!(board.chip.dma[0].transfer_count(), 1);
    assert_eq!(word(&board, 0x4000), 0x1122);
    assert_eq!(word(&board, 0x4002), 0);

    let fresh = [write(CDIC + 0x3ff8, 0x200)];
    script(&mut board, 2 * LINE, 3 * LINE, &fresh, &mut Seen::default());
    assert_eq!(word(&board, 0x4002), 0x5566);
    assert_eq!(board.wires.ipl.level, 3);
    assert_eq!(board.wires.dma_request, None);
}

#[test]
fn a_dma_write_to_dmactl_replaces_the_address_but_still_counts() {
    // U-4642. The first operand writes DMACTL, the second writes AUDCTL.
    // Rewriting the very same chip address is still a new request.
    for next in [0x0100, 0x0200] {
        let mut board = settled(HZ50);
        board.cdic.set_memory_word(0x100, next);
        board.cdic.set_memory_word(0x102, 0x0020);
        board.cdic.set_memory_word(0x200, 0x0040);
        let mut ops = channel_setup(0, 0x90, 2, CDIC + 0x3ff8).to_vec();
        ops.extend([write_byte(0x8000_4007, 0x8b), write(CDIC + 0x3ff8, 0x100)]);
        script(&mut board, LINE, 2 * LINE, &ops, &mut Seen::default());
        let expected = if next == 0x0100 { next } else { 0x0040 };
        assert_eq!(board.cdic.peek(0x3ffa), expected);
        assert_eq!(board.chip.dma[0].memory_address(), CDIC + 0x3ffc);
        assert_eq!(board.chip.dma[0].transfer_count(), 0);
        assert_eq!(board.wires.dma_request, None);
        assert_eq!(board.wires.ipl.level, 3);
    }
}

#[test]
fn byte_dma_wraps_in_chip_ram_and_preserves_the_other_lane() {
    // U-4642. The request comes before start, across a cut. Only
    // channel 1 sees it, even with channel 2 already waiting.
    for to_memory in [false, true] {
        let mut board = settled(HZ50);
        board.cdic.set_memory_word(0x3ffe, 0x1234);
        board.cdic.set_memory_word(0, 0x5678);
        let mut setup = vec![
            write(0x4000, 0xabcd),
            write(0x4002, 0xef01),
            write_byte(0x8000_4047, 0x80),
            write(CDIC + 0x3ff8, 0xffff),
        ];
        let operation = if to_memory { 0x80 } else { 0 };
        setup.extend(channel_setup(0, operation, 3, 0x4000));
        script(&mut board, LINE, 2 * LINE, &setup, &mut Seen::default());
        assert_eq!(board.wires.dma_request, Some(0x3ffe));
        assert_eq!(board.wires.dma_cycle, None);
        Board::validate_cut(HZ50, &board.scalars(), Time::cdi(2 * LINE)).unwrap();
        let mut master = Script::new(2 * LINE, &[write_byte(0x8000_4007, 0x8b)]);
        let mut at = 2 * LINE + 4 * CLOCK + 1;
        run(&mut board, &mut master, 2 * LINE, at, &mut ());
        for address in [0x3ffe, 0x3fff, 0] {
            assert_eq!(board.wires.dma_request, Some(address));
            Board::validate_cut(HZ50, &board.scalars(), Time::cdi(at)).unwrap();
            let after = board.wires.dma_cycle.unwrap().end.unwrap() + 1;
            run(&mut board, &mut master, at, after, &mut ());
            at = after;
        }
        if to_memory {
            assert_eq!(word(&board, 0x4000), 0x1234);
            assert_eq!(word(&board, 0x4002), 0x5601);
        } else {
            assert_eq!(board.cdic.memory_word(0x3ffe), 0xabcd);
            assert_eq!(board.cdic.memory_word(0), 0xef78);
        }
        assert_eq!(board.chip.dma[0].memory_address(), 0x4003);
        assert!(board.chip.dma[1].active());
        assert_eq!(board.wires.dma_request, None);
    }
}

#[test]
fn a_dma_bus_error_releases_the_request_without_counting_the_operand() {
    let mut board = settled(HZ50);
    let mut ops = vec![write(CSR1, 0x0009)]; // enable the bus error timer
    ops.extend(channel_setup(0, 0x90, 2, NOWHERE));
    ops.extend([write_byte(0x8000_4007, 0x8b), write(CDIC + 0x3ff8, 0x100)]);
    ops.extend([read(0x8000_4000), iack(3)]);
    let done = script(&mut board, LINE, 3 * LINE, &ops, &mut Seen::default());
    assert_eq!(done[8].data, 0x9009);
    assert_eq!(done[9].data, 59);
    assert_eq!(board.chip.dma[0].memory_address(), NOWHERE);
    assert_eq!(board.chip.dma[0].transfer_count(), 2);
    assert_eq!(board.wires.dma_request, None);
    assert_eq!(board.wires.dma_cycle, None);
}

#[test]
fn a_stalled_cdic_transfer_needs_an_active_channel_and_reset_releases_it() {
    let mut board = settled(HZ50);
    // Nothing answers the memory cycle and the bus error timer is off.
    let mut setup = channel_setup(0, 0x90, 2, NOWHERE).to_vec();
    setup.extend([write_byte(0x8000_4007, 0x8b), write(CDIC + 0x3ff8, 0x100)]);
    setup.push(read(0x4000)); // the processor waits behind DMA
    let mut master = Script::new(LINE, &setup);
    let cut = Time::cdi(2 * LINE + 1);
    run(&mut board, &mut master, LINE, cut.edge, &mut ());
    assert_eq!(master.done.len(), setup.len() - 1);
    let stalled = board.scalars();
    assert_eq!(stalled.wires.dma_cycle.unwrap().end, None);
    assert_eq!(stalled.wires.dma_request, Some(0x100));
    Board::validate_cut(HZ50, &stalled, cut).unwrap();
    let mut bad = stalled;
    bad.wires.dma_request = Some(0x4000);
    assert!(Board::validate(&bad).is_err());
    bad = stalled;
    bad.wires.dma_cycle.as_mut().unwrap().fault = false;
    assert!(Board::validate(&bad).is_err());
    bad = stalled;
    bad.wires.locked = true;
    assert!(Board::validate(&bad).is_err());

    board.reset(cut.edge);
    Board::validate_cut(HZ50, &board.scalars(), cut).unwrap();
    assert_eq!(board.wires.dma_cycle, None);
    assert_eq!(board.wires.dma_request, None);
    assert!(!board.chip.dma[0].active());
    let mut idle = board.scalars();
    idle.wires.dma_request = stalled.wires.dma_request;
    assert!(Board::validate(&idle).is_ok());
    idle.wires.dma_cycle = stalled.wires.dma_cycle;
    assert!(Board::validate(&idle).is_err());
}

#[test]
fn dma_does_not_part_an_indivisible_cycle() {
    let mut board = settled(HZ50);
    let mut ops = copy(0, true, 1, 0x0100);
    // The channel starts only now, on the read half.
    let start = ops.remove(5);
    let halves = [
        op(CycleKind::RmwRead, start.addr, Size::Byte, 0),
        op(CycleKind::RmwWrite, start.addr, Size::Byte, start.data),
        read(CDIC),
    ];
    ops.extend(halves);
    let done = script(
        &mut board,
        LINE + 200 * CLOCK,
        3 * LINE,
        &ops,
        &mut Seen::default(),
    );
    let gap = |index: usize| (done[index + 1].grant - done[index].end) / CLOCK;
    assert_eq!((gap(6), gap(7)), (0, 6));
}

// Picture

/// DCA instruction that loads the backdrop colour, and the one that ends.
const BACKDROP: u32 = 0xd800_0000;

#[test]
fn a_control_program_change_shows_from_the_fetch_on() {
    // The control program of channel 1 starts at 0x4000 and moves on by 64
    // bytes a line. The word for the third shown line changes one processor
    // clock before that line starts, or at its start, which is too late.
    let setup = [
        write(0x0400, 0x0000),
        write(0x0402, 0x0000),
        write(DCP1, 0x4000),
        write(DDR1, 0x0000),
        write(VSR1, 0x0000),
        write(DCR2, 0x0000),
        write(DCR1, 0x8300 | CF),
    ];
    let mut shown = Vec::new();
    for early in [true, false] {
        let mut board = settled(HZ50);
        script(&mut board, LINE, 2 * LINE, &setup, &mut Seen::default());
        // Find the first shown line of the next field.
        let mut seen = Seen::default();
        script(&mut board, 2 * LINE, 700 * LINE, &[], &mut seen);
        let row = seen
            .lines
            .iter()
            .rev()
            .find(|(_, line, _)| *line == Line::Active(0))
            .expect("a whole field")
            .0;
        let period = 312 * LINE;
        let row = row + period * (700 * LINE - row).div_ceil(period);
        let change = row + 2 * LINE - u64::from(early) * CLOCK;
        // The high half goes last: the word is a no-operation until then.
        let ops = [write(0x4082, 0x000f), write(0x4080, BACKDROP >> 16)];
        let mut master = Script::new(change - 4 * LINE, &[]);
        run(
            &mut board,
            &mut master,
            700 * LINE,
            change - 4 * LINE,
            &mut (),
        );
        let probe = script(
            &mut board,
            change - 4 * LINE,
            change - 2 * LINE,
            &ops[..1],
            &mut Seen::default(),
        );
        assert_eq!(probe[0].status, CycleStatus::Ok);
        // Place the end of the write by its known length.
        let mut seen = Seen::default();
        let last = 6 * CLOCK;
        script(&mut board, change - 2 * LINE, change - last, &[], &mut seen);
        let done = script(
            &mut board,
            change - last,
            change + 4 * LINE,
            &ops[1..],
            &mut seen,
        );
        assert_eq!(done[0].end, change);
        let colour = |row| {
            seen.lines
                .iter()
                .find(|(_, line, _)| *line == Line::Active(row))
                .map(|(_, _, pixels)| pixels[384])
                .unwrap()
        };
        shown.push((colour(2), colour(3)));
    }
    let [(early, after), (late, never)] = shown[..] else {
        unreachable!()
    };
    assert_ne!(early, late, "the change one clock before the fetch shows");
    assert_eq!(early, after, "and stays");
    // Too late for its line, and the program has moved on.
    assert_eq!(late, never);
}

// State

/// A program that keeps the units busy: interrupts of the CDIC and of the
/// SLAVE, a pointing device, a picture, and sleep in between. A 68000 cannot
/// address the devices on the chip, DMA among them.
pub(crate) fn busy() -> Vec<u8> {
    let program = Asm::default();
    let handler = program.here() + 0x100;
    let mut program = program
        .move_long(handler, 4 * 26)
        .move_long(handler, 4 * 28)
        .move_word(0x0001, CSR1)
        .move_word(0xc300, DCR1)
        .move_word(28, CDIC + 0x3ffc)
        .move_byte(0xf0, SLAVE + 7);
    let again = program.here();
    program = program
        .move_word(0x8000, CDIC + 0x3ff4)
        .words(&[0x4e72, 0x2000])
        .words(&[0x5279])
        .long(0x2000);
    let [.., high, low] = again.wrapping_sub(program.here() + 2).to_be_bytes();
    let back = u16::from_be_bytes([high, low]);
    program = program.words(&[0x6000, back]);
    while program.here() != handler {
        program = program.words(&[0x4e71]);
    }
    program
        .copy_byte(SLAVE + 1, 0x2010)
        .copy_byte(SLAVE + 5, 0x2011)
        .words(&[0x33f9])
        .long(CDIC + 0x3ff4)
        .long(0x2012)
        .move_byte(0xf0, SLAVE + 7)
        .words(&[0x4e73])
        .rom()
}

type Whole = (BoardScalars, Vec<Vec<u8>>, top_m68000::Scalars);

fn capture(board: &Board, cpu: &M68000) -> Whole {
    let mut blocks = Vec::new();
    board.blocks(|block| blocks.push(block.bytes().into()));
    let mut registers = M68000::scalar_seed(cpu.registers(), cpu.now());
    cpu.save_scalars(&mut registers);
    (board.scalars(), blocks, registers)
}

#[test]
fn a_cut_leaves_no_trace_in_the_run() {
    let end = SECOND / 40;
    let start = || {
        let mut board = board(HZ60, busy());
        board.connect_pointer(PointerPort::One, true);
        board.move_pointer(PointerPort::One, 30, 40, [false, true]);
        (board, processor(HZ60))
    };
    let (mut whole, mut cpu) = start();
    let mut picture = Seen::default();
    run(&mut whole, &mut cpu, 0, end, &mut picture);
    assert!(word(&whole, 0x2000) > 10, "the program did not run");

    let (mut cut, mut cpu_cut) = start();
    let mut parts = Seen::default();
    let mut from = 0;
    // Steps of a prime number of ticks fall anywhere in a cycle.
    let mut length = 7_919;
    while from < end {
        let to = end.min(from + length);
        run(&mut cut, &mut cpu_cut, from, to, &mut parts);
        let (scalars, blocks, registers) = capture(&cut, &cpu_cut);
        // Carry on in a new machine.
        let (mut next, mut cpu_next) = start();
        Board::validate_cut(HZ60, &scalars, Time::cdi(to)).unwrap();
        next.load_scalars(&scalars);
        let mut stored = blocks.iter();
        next.blocks_mut(|block| {
            assert!(MemBlock::write(block, 0, stored.next().unwrap()));
        });
        cpu_next.load_scalars(&registers);
        (cut, cpu_cut) = (next, cpu_next);
        from = to;
        length = length * 13 % 60_000_011;
    }
    assert!(capture(&whole, &cpu) == capture(&cut, &cpu_cut));
    let same = picture.lines == parts.lines;
    assert!(same, "the two pictures differ");
}

#[test]
fn a_cut_leaves_no_trace_in_a_dma_transfer() {
    let from = LINE + 200 * CLOCK;
    let to = from + 400 * CLOCK;
    for control in [0x00, 0x80] {
        let mut ops: Vec<_> = (0..8)
            .map(|index| write(CDIC + 0x100 + 2 * index, 0x1111 * (index + 1)))
            .collect();
        ops.extend(copy(control, true, 8, 0x0100));
        ops.extend([read(0x4000); 12]);
        let mut whole = settled(HZ50);
        let expected = script(&mut whole, from, to, &ops, &mut Seen::default());

        let mut cut = settled(HZ50);
        script(&mut cut, LINE, from, &[], &mut Seen::default());
        let mut master = Script::new(from, &ops);
        let mut inside = 0;
        let mut at = from;
        while at < to {
            let next = to.min(at + 23_011);
            run(&mut cut, &mut master, at, next, &mut ());
            let scalars = cut.scalars();
            inside += usize::from(cut.wires.dma_cycle.is_some());
            let mut other = settled(HZ50);
            Board::validate_cut(HZ50, &scalars, Time::cdi(next)).unwrap();
            other.load_scalars(&scalars);
            let mut stored: Vec<Vec<u8>> = Vec::new();
            cut.blocks(|block| stored.push(block.bytes().into()));
            let mut stored = stored.iter();
            other.blocks_mut(|block| {
                assert!(MemBlock::write(block, 0, stored.next().unwrap()));
            });
            cut = other;
            at = next;
        }
        assert!(inside > 8, "no cut fell inside a DMA cycle");
        assert_eq!(master.done, expected);
        let same = cut.scalars() == whole.scalars();
        assert!(same, "the two boards differ");
        assert_eq!(cut.dram(Channel::One), whole.dram(Channel::One));
        assert_eq!(&cut.dram(Channel::One)[0x400e..0x4010], [0x88, 0x88]);
    }
}

#[test]
fn a_state_no_run_reaches_is_refused() {
    let board = settled(HZ50);
    let cut = Time::cdi(LINE);
    let good = board.scalars();
    assert_eq!(Board::validate_cut(HZ50, &good, cut), Ok(()));
    assert!(Board::validate_cut(HZ50, &good, Time::md(LINE)).is_err());
    let refused = |change: fn(&mut Board)| {
        let mut other = settled(HZ50);
        change(&mut other);
        assert!(Board::validate_cut(HZ50, &other.scalars(), cut).is_err());
    };
    refused(|board| board.wires.at.timer += 1);
    refused(|board| board.wires.at.video = 0);
    refused(|board| board.wires.reset.level = 1);
    refused(|board| board.wires.release = Some(0));
    refused(|board| board.wires.dma_cycle = Some(board::DmaCycle::default()));
    refused(|board| board.pointers[0].dx = 1);
    refused(|board| {
        board.connect_pointer_class(PointerPort::One, Some(DeviceClass::Relative));
        board.pointers[0].x = 1;
    });
    refused(|board| {
        board.connect_pointer_class(PointerPort::One, Some(DeviceClass::Maneuvering));
        board.pointers[0].dx = 128;
    });
    refused(|board| {
        board.connect_pointer_class(PointerPort::One, Some(DeviceClass::Maneuvering));
        board.pointers[0].link.set_pen_down(true);
    });
    refused(|board| {
        board.connect_pointer_class(PointerPort::One, Some(DeviceClass::Absolute));
        board.pointers[0].dx = 1;
    });
    refused(|board| {
        board.connect_pointer_class(PointerPort::One, Some(DeviceClass::AbsoluteScreen));
        board.pointers[0].link.set_rts(DeviceClass::Relative, true);
    });
    refused(|board| board.wires.ipl.level = 8);
}
