// SPDX-License-Identifier: MPL-2.0
//! Programs written for these tests run from the firmware socket.

use alloc::{boxed::Box, vec, vec::Vec};

use top_disc::{CdMedia, CdSector, CdTrack, DiscSet, LeadIn, LidAction, mode2, subchannel::SubQ};
use top_psx::{
    Board as Model, ConsoleProfile, ConsoleRegion, DigitalPad,
    card::{CARD_LEN, FRAME_LEN},
    dma::{CHCR_BUSY, LIST_END, ordering_table_word, transfer_clocks},
    map::FIRMWARE_LEN,
    output::Sound,
    pad::button,
};
use top_r3000::{
    Bus, Width,
    cop0::{Excode, SR_IEC},
};

use crate::{BuildError, Halt, Machine};

const T0: u32 = 8;
const T1: u32 = 9;
const T2: u32 = 10;

/// A program as instruction words.
#[derive(Clone, Default)]
pub(crate) struct Program(pub(crate) Vec<u32>);

impl Program {
    /// Selects the RAM size of retail firmware.
    pub(crate) fn start() -> Self {
        let mut program = Self::default();
        program.store(0x1f80_1060, 0x0b88);
        program
    }

    pub(crate) fn set(&mut self, register: u32, value: u32) {
        self.0.push(0x3c00_0000 | register << 16 | value >> 16);
        self.0
            .push(0x3400_0000 | register << 21 | register << 16 | value & 0xffff);
    }

    /// `SW value, 0(address)` through T0 and T1.
    pub(crate) fn store(&mut self, address: u32, value: u32) {
        self.set(T0, address);
        self.set(T1, value);
        self.0.push(0xac00_0000 | T0 << 21 | T1 << 16);
    }

    /// `SH value, 0(address)`.
    pub(crate) fn store_half(&mut self, address: u32, value: u32) {
        self.store(address, value);
        self.replace_last(0xa400_0000);
    }

    /// `SB value, 0(address)`.
    pub(crate) fn store_byte(&mut self, address: u32, value: u32) {
        self.store(address, value);
        self.replace_last(0xa000_0000);
    }

    /// Gives the last store another operation.
    fn replace_last(&mut self, operation: u32) {
        if let Some(word) = self.0.last_mut() {
            *word = operation | *word & 0x03ff_ffff;
        }
    }

    /// `LW` from a device address and `SW` to RAM.
    pub(crate) fn copy(&mut self, from: u32, to: u32) {
        self.set(T0, from);
        self.set(T1, to);
        self.0.push(0x8c00_0000 | T0 << 21 | T2 << 16);
        self.0.push(0);
        self.0.push(0xac00_0000 | T1 << 21 | T2 << 16);
    }

    /// Writes the status register of coprocessor 0.
    pub(crate) fn status(&mut self, value: u32) {
        self.set(T0, value);
        self.0.push(0x4080_0000 | T0 << 16 | 12 << 11);
    }

    fn build(self, region: ConsoleRegion) -> (Machine, usize) {
        self.build_for(Model::Pu18, region)
    }

    fn build_for(self, board: Model, region: ConsoleRegion) -> (Machine, usize) {
        let length = self.0.len();
        let profile = ConsoleProfile::new(board, region);
        let machine = Machine::new(profile, self.image(), DiscSet::default()).unwrap();
        (machine, length)
    }

    /// The program as a firmware image that ends in a closing loop.
    pub(crate) fn image(mut self) -> Box<[u8]> {
        // A branch to itself and its delay slot.
        self.0.extend([0x1000_ffff, 0]);
        let mut image = vec![0; FIRMWARE_LEN as usize];
        for (bytes, word) in image.chunks_exact_mut(4).zip(self.0) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        image.into()
    }

    /// Runs the program to its closing loop on an NTSC console.
    fn run(self) -> Machine {
        let (mut machine, length) = self.build(ConsoleRegion::NorthAmerica);
        for _ in 0..length {
            machine.step().unwrap();
        }
        machine
    }
}

/// Card contents of one value.
pub(crate) fn card_of(value: u8) -> Box<[u8; CARD_LEN]> {
    vec![value; CARD_LEN].try_into().unwrap()
}

fn ram_word(machine: &Machine, address: usize) -> u32 {
    let bytes = &machine.board().ram()[address..address + 4];
    u32::from_le_bytes(bytes.try_into().unwrap())
}

#[test]
fn the_firmware_must_have_its_size() {
    let profile = ConsoleProfile::new(Model::Pu18, ConsoleRegion::Japan);
    let image: Box<[u8]> = vec![0; 16].into();
    assert_eq!(
        Machine::new(profile, image, DiscSet::default()).err(),
        Some(BuildError::FirmwareSize(16))
    );
}

#[test]
fn retail_models_report_their_gpu_through_the_cpu_ports() {
    const GP0: u32 = 0x1f80_1810;
    const GP1: u32 = 0x1f80_1814;
    let mut program = Program::start();
    program.store(GP0, 0xe40d_4321);
    program.store(GP1, 0x1000_0004);
    program.copy(GP0, 0x8000_0100);
    // Index 7 on GPU-0 leaves the latched corner alone, even after a
    // change to the live register. A second read sees the same word.
    program.store(GP0, 0xe400_0000);
    program.store(GP1, 0x1000_0007);
    program.copy(GP0, 0x8000_0104);
    program.copy(GP0, 0x8000_0108);
    program.store(GP0, 0xe100_3fff);
    program.store(GP1, 0x0800_0080);
    program.copy(GP1, 0x8000_010c);
    let early = (0x0005_4321, 0x0005_4321, 0x07ff);
    let later = (0x000d_4321, 2, 0xe7ff);
    let late_pal = ConsoleProfile::new(Model::Pu8Late, ConsoleRegion::Europe);
    for (profile, (corner, version, status)) in [
        (ConsoleProfile::for_model(1000).unwrap(), early),
        (ConsoleProfile::for_model(1002).unwrap(), early),
        (late_pal, later),
        (ConsoleProfile::for_model(5501).unwrap(), later),
        (ConsoleProfile::for_model(102).unwrap(), later),
    ] {
        let mut machine =
            Machine::new(profile, program.clone().image(), DiscSet::default()).unwrap();
        for _ in &program.0 {
            machine.step().unwrap();
        }
        assert_eq!(ram_word(&machine, 0x100), corner);
        assert_eq!(ram_word(&machine, 0x104), version);
        assert_eq!(ram_word(&machine, 0x108), version);
        assert_eq!(ram_word(&machine, 0x10c) & 0xffff, status);
    }
}

#[test]
fn a_program_writes_ram_and_sees_its_mirrors() {
    let mut program = Program::start();
    program.store(0x8000_1000, 0x1234_5678);
    program.copy(0xa060_1000, 0x8000_1004);
    let machine = program.run();
    assert_eq!(ram_word(&machine, 0x1000), 0x1234_5678);
    assert_eq!(ram_word(&machine, 0x1004), 0x1234_5678);
}

#[test]
fn ram_past_its_window_is_a_bus_error() {
    let mut program = Program::start();
    program.store(0x8080_0000, 1);
    let (mut machine, length) = program.build(ConsoleRegion::Japan);
    let mut last = None;
    for _ in 0..length {
        last = machine.step().unwrap().exception;
    }
    assert_eq!(last.unwrap().code, Excode::BusData);
}

/// Counts from one start of the vertical blank to the next: system clocks
/// and lines.
fn field(region: ConsoleRegion, mode: u32) -> (u64, u32) {
    let mut program = Program::start();
    program.store(0x1f80_1814, 0x0800_0000 | mode);
    let (mut machine, length) = program.build(region);
    for _ in 0..length {
        machine.step().unwrap();
    }
    let mut starts = Vec::new();
    let mut lines = 0;
    let mut beam = *machine.board().beam();
    while starts.len() < 3 {
        machine.step().unwrap();
        let next = *machine.board().beam();
        if starts.len() == 2 {
            lines += u32::from(next.line() != beam.line());
        }
        if next.in_vblank() && !beam.in_vblank() {
            starts.push(machine.board().clock());
        }
        beam = next;
    }
    (starts[2] - starts[1], lines)
}

#[test]
fn a_field_has_its_documented_length() {
    // Video clocks of a field times system clocks per video clock.
    let expected = |lines: u64, half: u64, den: u64, num: u64| lines * half * den / (2 * num);
    let near = |found: u64, wanted: u64| found.abs_diff(wanted) <= 200;

    let (clocks, lines) = field(ConsoleRegion::NorthAmerica, 0);
    assert_eq!(lines, 263);
    assert!(near(clocks, expected(263, 6825, 9_856, 15_625)), "{clocks}");

    let (clocks, lines) = field(ConsoleRegion::Europe, 8);
    assert_eq!(lines, 314);
    assert!(near(clocks, expected(314, 6810, 1_785, 2_804)), "{clocks}");
}

#[test]
fn interlaced_fields_share_an_odd_number_of_lines() {
    let mut program = Program::start();
    program.store(0x1f80_1814, 0x0800_0024);
    let (mut machine, _) = program.build(ConsoleRegion::NorthAmerica);
    let mut fields = Vec::new();
    let mut last = 0;
    while fields.len() < 5 {
        machine.step().unwrap();
        let beam = machine.board().beam();
        if beam.line() == 0 && last > 0 {
            fields.push((last + 1, beam.odd_field()));
        }
        last = beam.line();
    }
    // The first field began before the mode was set.
    assert_eq!(
        fields[1..],
        [(262, false), (263, true), (262, false), (263, true)]
    );
}

#[test]
fn timer_1_counts_lines_and_timer_2_counts_clocks() {
    let mut program = Program::start();
    program.store(0x1f80_1114, 0x0100);
    program.store(0x1f80_1124, 0x0200);
    let mut machine = program.run();
    let start = machine.board().clock();
    let line = machine.board().beam().line();
    machine.run(200_000).unwrap();
    let passed = machine.board().clock() - start;
    let lines = u32::from(machine.board().beam().line() - line);

    let mut read = |offset: u32| {
        use top_r3000::{Bus, Width};
        machine
            .board_mut()
            .load(0x1f80_1100 + offset, Width::Half)
            .unwrap()
    };
    let (counted, eighths) = (read(0x10), read(0x20));
    // The program's last clocks and the open line are not in `passed`.
    assert!(counted.abs_diff(lines) <= 1, "{counted} {lines}");
    assert!(u64::from(eighths).abs_diff(passed / 8) <= 4, "{eighths}");
}

#[test]
fn the_ordering_table_takes_its_documented_time() {
    let words = 0x100;
    let mut program = Program::start();
    program.store(0x1f80_10f0, 0x0800_0000);
    program.store(0x1f80_10e0, 0x0001_0000);
    program.store(0x1f80_10e4, words);
    let (mut machine, length) = program.build(ConsoleRegion::Asia);
    for _ in 0..length {
        machine.step().unwrap();
    }
    // The same store without a transfer, then with it.
    let store = |machine: &mut Machine, value| {
        use top_r3000::{Bus, Width};
        let board = machine.board_mut();
        board.store(0x1f80_10e8, Width::Word, value).unwrap();
        let start = board.clock();
        board.serve_transfer();
        while board.stopped > 0 {
            board.pass_stop();
        }
        board.clock() - start
    };
    assert_eq!(store(&mut machine, 0), 0);
    let clocks = store(&mut machine, 0x1100_0002);
    assert_eq!(
        clocks,
        u64::from(transfer_clocks(top_psx::Device::OrderingTable, words, 0))
    );
    assert_eq!(
        ram_word(&machine, 0x1_0000),
        ordering_table_word(0x1_0000, false)
    );
    assert_eq!(ram_word(&machine, 0x1_0000 - 0x3fc), LIST_END);
    let channel = machine.board().dma.channel(top_psx::Device::OrderingTable);
    assert_eq!(channel.chcr() & CHCR_BUSY, 0);
}

#[test]
fn only_a_started_channel_needs_its_request_line() {
    use top_psx::dma::{CHANNELS, CHCR_TRIGGER};
    let (mut machine, _) = Program::start().build(ConsoleRegion::Asia);
    let board = machine.board_mut();
    // The sound and graphics chips ask, and every channel is enabled.
    board.store(0x1f80_1daa, Width::Half, 0x0020).unwrap();
    board.store(0x1f80_1814, Width::Word, 0x0400_0001).unwrap();
    board.store(0x1f80_10f0, Width::Word, 0x0fed_cba9).unwrap();
    for started in 0..1_u32 << CHANNELS {
        for channel in 0..CHANNELS as u32 {
            let on = (started >> channel & 1) * (CHCR_BUSY | CHCR_TRIGGER);
            // Channel 1 is in request mode, channel 2 follows a list.
            let mode = [0, 1, 2, 0, 0, 0, 0][channel as usize] << 9;
            board.dma.write(channel * 16 + 8, on | mode);
        }
        for open in [0, 0x55, 0x7f] {
            board.open = open;
            assert_eq!(u32::from(board.busy_channels()), started);
            assert_eq!(
                board.dma.winner(board.requests(board.busy_channels())),
                board.dma.winner(board.requests(0x7f)),
                "{started:#x} {open:#x}"
            );
        }
    }
}

#[test]
fn a_command_list_fills_the_picture() {
    let mut program = Program::start();
    // Two nodes: a fill of 16 by 2 pixels, then an empty one.
    program.store(0x8000_2000, 0x0300_3000);
    program.store(0x8000_2004, 0x0200_00f8);
    program.store(0x8000_2008, 0x0004_0010);
    program.store(0x8000_200c, 0x0002_0010);
    program.store(0x8000_3000, LIST_END);
    program.store(0x1f80_1814, 0x0400_0002);
    program.store(0x1f80_10f0, 0x0000_0800);
    program.store(0x1f80_10f4, 0x0084_0000);
    program.store(0x1f80_10a0, 0x0000_2000);
    program.store(0x1f80_10a8, 0x0100_0401);
    // Let the fill release the request for the final header.
    program.0.extend([0; 36]);
    program.copy(0x1f80_1070, 0x8000_0100);
    let machine = program.run();
    let pixel = |x: usize, y: usize| machine.board().video_memory().get(y * 1024 + x);
    assert_eq!(pixel(16, 4), 0x001f);
    assert_eq!(pixel(31, 5), 0x001f);
    assert_eq!((pixel(32, 4), pixel(16, 6)), (0, 0));
    // The end of the list raised the DMA interrupt request.
    assert_eq!(ram_word(&machine, 0x100) & 8, 8);
}

const QUAD_WIDTH: u32 = 640;
const QUAD_HEIGHT: u32 = 480;

/// First node draws a 640 by 480 quad and optionally more commands. The
/// CPU can write the second node while the GPU is busy with the first.
pub(crate) fn screen_list(tail: &[u32], link: u32) -> Program {
    let mut program = Program::start();
    let bottom = QUAD_HEIGHT << 16;
    let quad = [0x2800_00ff, 0, QUAD_WIDTH, bottom, bottom | QUAD_WIDTH];
    let words = u32::try_from(quad.len() + tail.len()).unwrap();
    program.store(0x8000_2000, words << 24 | link);
    for (address, word) in (0x8000_2004..)
        .step_by(4)
        .zip(quad.into_iter().chain(tail.iter().copied()))
    {
        program.store(address, word);
    }
    let corner = (QUAD_HEIGHT - 1) << 10 | (QUAD_WIDTH - 1);
    program.store(0x1f80_1810, 0xe400_0000 | corner);
    program.store(0x1f80_1814, 0x0400_0002);
    program.store(0x1f80_10f0, 0x0000_0800);
    program.store(0x1f80_10a0, 0x0000_2000);
    program.store(0x1f80_10a8, 0x0100_0401);
    program
}

/// Single-source (Mednafen), GPU note 26. The timing starts on the last
/// vertex word, after the list header and all five word transfers.
const QUAD_CLOCKS: u32 = 65 + QUAD_WIDTH * QUAD_HEIGHT / 2;

#[test]
fn a_list_waits_for_drawing_before_fetching_a_rewritten_link() {
    const READY: u32 = 1 << 28 | 1 << 26 | 1 << 25;
    let mut program = screen_list(&[], 0x3000);
    let start_dma = program.0.len();
    // Initially this link reads zero. Reading that too early leads to an
    // endless chain of empty nodes at address zero (issue #4301).
    program.store(0x8000_3004, 0x6800_ff00);
    program.store(0x8000_3008, 0);
    program.store(0x8000_3000, 0x0200_0000 | LIST_END);
    let (mut machine, length) = program.build(ConsoleRegion::NorthAmerica);
    for _ in 0..start_dma {
        machine.step().unwrap();
    }
    // The last vertex just arrived. The CPU still has to fetch the code
    // for the second node's stores at the firmware socket's reset speed.
    let draw_end = machine.board().clock() + u64::from(QUAD_CLOCKS);
    assert_eq!(machine.board().gpu().wait(), Some(QUAD_CLOCKS));
    assert_eq!(ram_word(&machine, 0x3000), 0);
    for _ in start_dma..length {
        machine.step().unwrap();
    }
    assert_eq!(ram_word(&machine, 0x3000), 0x0200_0000 | LIST_END);
    let board = machine.board_mut();
    let channel = top_psx::Device::Gpu;
    assert!(board.dma.channel(channel).busy());
    assert_eq!(board.dma.channel(channel).madr(), 0x3000);
    let left = board.gpu.wait().unwrap();
    assert_eq!(board.clock() + u64::from(left), draw_end);
    board.run(left - 1);
    board.serve_transfer();
    assert_eq!(board.stopped, 0);
    assert_eq!(board.gpu.read_status() & READY, 0);
    assert_eq!(board.video_memory.get(0), 31);
    board.run(1);
    assert_eq!(board.gpu.read_status() & READY, READY);
    board.serve_transfer();
    while board.stopped > 0 {
        board.pass_stop();
    }
    assert!(!board.dma.channel(channel).busy());
    assert_eq!(board.dma.channel(channel).madr(), LIST_END);
    assert_eq!(board.video_memory.get(0), 0x03e0);
    // The last word has arrived but its dot still occupies the GPU.
    assert_eq!(board.gpu.wait(), Some(10));
}

#[test]
fn a_full_gpu_fifo_loses_dma_words_only_on_the_early_board() {
    // The quad occupies the chip for the entire tail of the same list
    // node. Eight two-word dots fit before the ninth needs a free slot.
    let tail: Vec<_> = (0..9).flat_map(|x| [0x6800_ff00, x]).collect();
    let program = screen_list(&tail, LIST_END);
    for (model, ninth) in [(Model::Pu8Early, 0x001f), (Model::Pu8Late, 0x03e0)] {
        let (mut machine, length) = program
            .clone()
            .build_for(model, ConsoleRegion::NorthAmerica);
        for _ in 0..length {
            machine.step().unwrap();
        }
        // Allow the quad and all nine dots to finish.
        machine.run(u64::from(QUAD_CLOCKS) + 200).unwrap();
        let board = machine.board();
        assert!(!board.dma.channel(top_psx::Device::Gpu).busy());
        assert_eq!(board.gpu().queued(), 0);
        for x in 0..8 {
            assert_eq!(board.video_memory().get(x), 0x03e0);
        }
        assert_eq!(board.video_memory().get(8), ninth);
        assert_eq!(board.video_memory().get(9), 0x001f);
    }
}

#[test]
fn a_cpu_store_waits_for_space_behind_a_drawing_command() {
    let mut program = screen_list(&[], LIST_END);
    for x in 0..20 {
        program.store(0x1f80_1810, 0x6800_ff00);
        program.store(0x1f80_1810, x);
    }
    let mut machine = program.run();
    machine.run(200).unwrap();
    for x in 0..20 {
        assert_eq!(machine.board().video_memory().get(x), 0x03e0);
    }
    assert_eq!(machine.board().gpu().wait(), None);
}

#[test]
fn a_list_that_leaves_ram_ends_in_a_bus_error() {
    let mut program = Program::start();
    program.store(0x8000_2000, 0x0080_0000);
    program.store(0x1f80_1814, 0x0400_0002);
    program.store(0x1f80_10f0, 0x0000_0800);
    program.store(0x1f80_10a0, 0x0000_2000);
    program.store(0x1f80_10a8, 0x0100_0401);
    program.0.extend([0; 2]);
    program.copy(0x1f80_10f4, 0x8000_0100);
    let machine = program.run();
    assert_eq!(ram_word(&machine, 0x100) & 0x8000_8000, 0x8000_8000);
    assert!(!machine.board().dma.channel(top_psx::Device::Gpu).busy());
}

#[test]
fn a_chopped_burst_lets_the_processor_run_between_its_windows() {
    let mut program = Program::start();
    program.store(0x1f80_10f0, 0x0008_0000);
    program.store(0x1f80_10c0, 0x0000_4000);
    program.store(0x1f80_10c4, 0x10);
    // Four words, then sixteen clocks for the processor.
    program.store(0x1f80_10c8, 0x1142_0101);
    let (mut machine, length) = program.build(ConsoleRegion::Asia);
    for _ in 0..length {
        machine.step().unwrap();
    }
    let left = |machine: &Machine| machine.board().dma.channel(top_psx::Device::Spu).bcr();
    assert_eq!(left(&machine), 12);
    let start = machine.board().clock();
    while left(&machine) == 12 {
        machine.step().unwrap();
    }
    assert!(machine.board().clock() - start >= 16);
    machine.run(2_000).unwrap();
    assert!(!machine.board().dma.channel(top_psx::Device::Spu).busy());
}

#[test]
fn the_vertical_blank_interrupts_the_processor() {
    let mut program = Program::start();
    program.store(0x1f80_1074, 1);
    // Interrupt input 2, enabled, with the vectors in RAM.
    program.status(SR_IEC | 1 << 10);
    let (mut machine, length) = program.build(ConsoleRegion::NorthAmerica);
    let mut taken = None;
    for _ in 0..1_000_000 {
        let blank = machine.board().beam().in_vblank();
        let step = machine.step().unwrap();
        if let Some(exception) = step.exception {
            taken = Some((exception, blank));
            break;
        }
    }
    let (exception, blank) = taken.unwrap();
    assert_eq!(exception.code, Excode::Interrupt);
    assert_eq!(exception.vector, 0x8000_0080);
    let closing = 0xbfc0_0000 + 4 * length as u32;
    assert!((closing..=closing + 4).contains(&exception.epc));
    assert!(blank);
}

/// A machine that waits in its closing loop, with the window and the
/// interrupts of the CD controller open.
fn disc_bench(board: Model, region: ConsoleRegion) -> Machine {
    let mut program = Program::start();
    program.store(0x1f80_1018, 0x0002_0843);
    let (machine, length) = program.build_for(board, region);
    ready_bench(machine, length)
}

fn ready_bench(mut machine: Machine, length: usize) -> Machine {
    for _ in 0..length {
        machine.step().unwrap();
    }
    disc_write(&mut machine, 0, 1);
    disc_write(&mut machine, 2, 0x1f);
    disc_write(&mut machine, 0, 0);
    machine
}

fn disc_write(machine: &mut Machine, port: u32, value: u32) {
    let board = machine.board_mut();
    board.store(0x1f80_1800 + port, Width::Byte, value).unwrap();
    board.finish(0);
}

/// Runs to the interrupt of the CD controller. Returns the clocks that
/// passed, the response type and its bytes.
fn disc_answer(machine: &mut Machine) -> (u64, u32, Vec<u32>) {
    let start = machine.board().clock();
    let limit = start + 3_000_000;
    while machine.board_mut().load(0x1f80_1070, Width::Word).unwrap() & 4 == 0 {
        assert!(machine.board().clock() < limit, "no response");
        machine.step().unwrap();
    }
    let clocks = machine.board().clock() - start;
    disc_write(machine, 0, 1);
    let board = machine.board_mut();
    let mut read = |port: u32| board.load(0x1f80_1800 + port, Width::Byte).unwrap();
    let kind = read(3) & 7;
    let mut bytes = Vec::new();
    while read(0) & 0x20 != 0 {
        bytes.push(read(1));
    }
    (clocks, kind, bytes)
}

#[test]
fn the_disc_controller_answers_with_an_interrupt() {
    for (board, region, version) in [
        (Model::Pu7, ConsoleRegion::Japan, [0x94, 0x09, 0x19, 0xc0]),
        (Model::Pu18, ConsoleRegion::Japan, [0x96, 0x09, 0x12, 0xc2]),
        (Model::Pu18, ConsoleRegion::Europe, [0x97, 0x01, 0x10, 0xc2]),
        (Model::Pm41, ConsoleRegion::Europe, [0x99, 0x02, 0x01, 0xc3]),
    ] {
        let mut machine = disc_bench(board, region);
        disc_write(&mut machine, 2, 0x20);
        disc_write(&mut machine, 1, 0x19);
        let (clocks, kind, bytes) = disc_answer(&mut machine);
        // The loop looks once for each instruction, and those are slow.
        assert!((0x5cf4..0x5cf4 + 500).contains(&clocks), "{clocks}");
        assert_eq!((kind, bytes), (3, version.to_vec()));
    }
}

#[test]
fn an_opened_lid_interrupts() {
    let mut machine = disc_bench(Model::Pu18, ConsoleRegion::NorthAmerica);
    machine.move_lid(LidAction::Open).unwrap();
    assert_eq!(disc_answer(&mut machine), (0, 5, vec![0x11, 0x08]));
}

/// Sends bytes to connector 0 as the firmware does: each one after the
/// acknowledge of the last. Returns the answers.
fn pad_exchange(machine: &mut Machine, sent: &[u8]) -> Vec<u32> {
    let port = |machine: &mut Machine, offset: u32, value: u32| {
        let board = machine.board_mut();
        board
            .store(0x1f80_1040 + offset, Width::Half, value)
            .unwrap();
        board.finish(0);
    };
    port(machine, 0xe, 0x0088);
    port(machine, 0xa, 0);
    let mut answers = Vec::new();
    for (index, &byte) in sent.iter().enumerate() {
        port(machine, 0xa, 0x1013);
        let board = machine.board_mut();
        board.store(0x1f80_1070, Width::Word, !0x80).unwrap();
        port(machine, 0x0, u32::from(byte));
        machine.run(3_000).unwrap();
        let board = machine.board_mut();
        let requests = board.load(0x1f80_1070, Width::Word).unwrap();
        // Every byte but the last is acknowledged.
        assert_eq!(requests & 0x80 != 0, index + 1 < sent.len(), "{index}");
        answers.push(board.load(0x1f80_1040, Width::Byte).unwrap());
    }
    answers
}

#[test]
fn a_program_reads_the_pad() {
    let mut machine = Program::start().run();
    let read = [0x01, 0x42, 0, 0, 0];
    // Nothing is plugged in: no acknowledge after the first byte.
    assert_eq!(pad_exchange(&mut machine, &read[..1]), [0xff]);
    machine.set_pad(0, Some(DigitalPad::new()));
    machine.set_buttons(0, button::START | button::CROSS);
    let answers = pad_exchange(&mut machine, &read);
    assert_eq!(answers, [0xff, 0x41, 0x5a, 0xf7, 0xbf]);
}

#[test]
fn the_sound_comes_at_48_khz() {
    let mut machine = Program::start().run();
    let time = machine.board().timebase();
    assert_eq!(time.ticks_per_second(), 48_000 * time.host_sample());
    machine.take_audio();
    let before = machine.now().edge.div_ceil(time.host_sample());
    machine.run(100_000).unwrap();
    let frames = machine.now().edge.div_ceil(time.host_sample()) - before;
    assert_eq!(machine.take_audio().len() as u64, frames);
    assert!(machine.take_audio().is_empty());
}

#[test]
fn two_runs_agree() {
    let run = || {
        let mut program = Program::start();
        program.store(0x1f80_1114, 0x0100);
        let mut machine = program.run();
        machine.run(300_000).unwrap();
        let board = machine.board();
        (board.clock(), *board.beam(), machine.cpu().pc())
    };
    assert_eq!(run(), run());
}

#[test]
fn time_ends_with_an_error_and_an_unchanged_machine() {
    let mut machine = Program::start().run();
    let time = machine.board().timebase();
    let board = machine.board_mut();
    board.clock = time.horizon() / time.system_clock() - 100;
    board.sound = Sound::starting_at(board.edge(), time);
    let mut steps = 0;
    while machine.step().is_ok() {
        steps += 1;
    }
    assert!(steps > 0);
    let before = (machine.now(), *machine.cpu().snapshot());
    assert!(before.0.edge >= time.horizon());
    assert_eq!(machine.step().unwrap_err(), Halt::Horizon);
    assert_eq!((machine.now(), *machine.cpu().snapshot()), before);
}

/// A frame written by a program ends up in the card, and comes out as it was.
#[test]
fn a_program_writes_a_card() {
    let mut machine = Program::start().run();
    let mut contents = card_of(0x11);
    assert_eq!(machine.card(0), None);
    machine.set_card(0, Some(&contents));
    let frame: [u8; FRAME_LEN] = core::array::from_fn(|index| index as u8 ^ 0x5a);
    let checksum = frame.iter().fold(2, |sum, byte| sum ^ byte);
    let mut sent = vec![0x81, 0x57, 0, 0, 0, 2];
    sent.extend(frame);
    sent.extend([checksum, 0, 0, 0]);
    let answers = pad_exchange(&mut machine, &sent);
    assert_eq!(answers[..4], [0xff, 0x08, 0x5a, 0x5d]);
    assert_eq!(answers.last(), Some(&0x47));
    contents[2 * FRAME_LEN..3 * FRAME_LEN].copy_from_slice(&frame);
    assert_eq!(machine.card(0), Some(&contents[..]));
    assert_eq!(machine.card(1), None);

    machine.set_card(0, None);
    assert_eq!(machine.card(0), None);
    assert!(
        machine.board().endpoint.card_memory[0]
            .bytes()
            .iter()
            .all(|&byte| byte == 0)
    );
    assert_eq!(pad_exchange(&mut machine, &[0x81]), [0xff]);
}

/// Crate note 16.
#[test]
fn a_reset_keeps_the_memories_and_what_is_plugged_in() {
    let mut program = Program::start();
    program.store(0x8000_1000, 0x1234_5678);
    program.store(0x1f80_1074, 0x7f);
    program.store(0x1f80_1814, 0x0300_0000);
    let mut machine = program.run();
    machine.set_pad(0, Some(DigitalPad::new()));
    machine.set_card(1, Some(&card_of(7)));
    machine.move_lid(LidAction::Open).unwrap();
    machine.board_mut().video_memory.set(5, 0x7fff);
    let before = machine.now().edge;
    let frames = machine.take_audio().len();
    assert!(!machine.board().gpu().display().off);

    machine.reset();
    assert_eq!(machine.now().edge, before);
    assert_eq!(machine.cpu().pc(), 0xbfc0_0000);
    assert!(machine.board().gpu().display().off);
    let mask = machine.board_mut().load(0x1f80_1074, Width::Word).unwrap();
    machine.board_mut().finish(0);
    assert_eq!(mask, 0);
    assert_eq!(ram_word(&machine, 0x1000), 0x1234_5678);
    assert_eq!(machine.board().video_memory().get(5), 0x7fff);
    assert_eq!(
        machine.board().endpoint.front.pads()[0],
        Some(DigitalPad::new())
    );
    assert_eq!(machine.card(1), Some(&card_of(7)[..]));
    assert_eq!(machine.lid(), (true, None));

    // The program runs again, and the sound goes on where it was.
    machine.run(20_000).unwrap();
    assert!(!machine.board().gpu().display().off);
    let time = machine.board().timebase();
    let total = machine.now().edge.div_ceil(time.host_sample());
    assert_eq!(frames as u64 + machine.take_audio().len() as u64, total);
}

/// A disc with one data track of 40 sectors, for consoles sold in Europe.
/// Every user byte of a sector is its frame number.
pub(crate) fn data_disc() -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let sectors: Vec<_> = (0..190_u32).map(data_sector).collect();
    let lead_in = LeadIn {
        disc_type: None,
        wobble: Some(*b"SCEE"),
    };
    CdMedia::new(Box::new([track]), 190)
        .unwrap()
        .with_sectors(sectors.into())
        .unwrap()
        .with_lead_in(lead_in)
}

fn data_sector(frame: u32) -> CdSector {
    let bcd = |value: u32| (((value / 10) << 4) | (value % 10)) as u8;
    let time = [0, bcd(frame / 75), bcd(frame % 75)];
    let mut raw = [0; mode2::SECTOR_BYTES];
    raw[..12].copy_from_slice(&mode2::SYNC);
    raw[12..15].copy_from_slice(&time);
    raw[15] = mode2::MODE;
    raw[16..24].copy_from_slice(&[0, 0, 8, 0, 0, 0, 8, 0]);
    raw[24..24 + 2048].fill(frame as u8);
    mode2::seal_form1(&mut raw);
    let mut subcode = [0; 96];
    let index = u8::from(frame >= 150);
    let [m, s, f] = time;
    SubQ::sealed([0x41, 1, index, 0, 0, 0, 0, m, s, f]).pack(&mut subcode);
    CdSector { raw, subcode }
}

/// Lets time pass with the processor stopped, as in a transfer.
pub(crate) fn idle(machine: &mut Machine, clocks: u32) -> Result<(), Halt> {
    machine.board_mut().stopped = clocks;
    while machine.board().stopped > 0 {
        machine.advance()?;
    }
    Ok(())
}

/// The console with a disc in it, after its motor has started.
pub(crate) fn turning_disc(discs: Vec<CdMedia>) -> Machine {
    let mut program = Program::start();
    program.store(0x1f80_1018, 0x0002_0843);
    let length = program.0.len();
    let profile = ConsoleProfile::new(Model::Pu18, ConsoleRegion::Europe);
    let discs = DiscSet::new(discs.into()).unwrap();
    let machine = Machine::new(profile, program.image(), discs).unwrap();
    let mut machine = ready_bench(machine, length);
    idle(&mut machine, 34_000_000).unwrap();
    machine
}

/// Sends a command and expects its acknowledge.
pub(crate) fn disc_command(machine: &mut Machine, number: u32, parameters: &[u32]) {
    for &parameter in parameters {
        disc_write(machine, 2, parameter);
    }
    disc_write(machine, 1, number);
    assert_eq!(disc_answer(machine).1, 3);
    end_answer(machine);
}

/// Acknowledges a response in the controller and at the processor.
fn end_answer(machine: &mut Machine) {
    disc_write(machine, 0, 1);
    disc_write(machine, 3, 0x1f);
    disc_write(machine, 0, 0);
    let board = machine.board_mut();
    board.store(0x1f80_1070, Width::Word, !4).unwrap();
    board.finish(0);
}

#[test]
fn cd_sector_inspection_follows_the_pipeline_without_consuming_the_response() {
    let mut machine = turning_disc(vec![data_disc()]);
    disc_command(&mut machine, 0x0e, &[0x80]);
    disc_command(&mut machine, 0x02, &[0, 2, 4]);
    disc_command(&mut machine, 0x06, &[]);
    // The target sector has reached the host once the drive has read two more.
    while !machine.board().endpoint.cdc.pending() {
        machine.step().unwrap();
        assert!(machine.board().clock() < 40_000_000);
    }
    let cdc = &machine.board().endpoint.cdc;
    let before = cdc.snapshot();
    let latest = machine.cd_sector(0).unwrap();
    let previous = machine.cd_sector(1).unwrap();
    assert_eq!(&latest[12..20], &[0, 2, 6, 2, 0, 0, 8, 0]);
    assert_eq!((latest[24], previous[24]), (156, 155));
    assert!(machine.cd_sector(2).is_none());
    assert!(machine.cd_sector(usize::MAX).is_none());
    assert_eq!(cdc.snapshot(), before);
    let (_, kind, bytes) = disc_answer(&mut machine);
    assert_eq!((kind, bytes), (1, vec![0x22]));
    machine.move_lid(LidAction::Open).unwrap();
    assert!(machine.cd_sector(0).is_none());
}

#[test]
fn a_transfer_takes_a_sector_from_the_disc() {
    let mut machine = turning_disc(vec![data_disc()]);
    disc_command(&mut machine, 0x0e, &[0x80]);
    disc_command(&mut machine, 0x02, &[0, 2, 4]);
    disc_command(&mut machine, 0x06, &[]);
    let (_, kind, bytes) = disc_answer(&mut machine);
    assert_eq!((kind, bytes), (1, vec![0x22]));
    disc_write(&mut machine, 0, 0);
    disc_write(&mut machine, 3, 0x80);

    let board = machine.board_mut();
    assert_eq!(board.load(0x1f80_1800, Width::Byte).unwrap() & 0x40, 0x40);
    for (address, value) in [
        (0x1f80_10f0, 0x8000),
        (0x1f80_10b0, 0x2000),
        (0x1f80_10b4, 0x0001_0200),
        (0x1f80_10b8, 0x1100_0000),
    ] {
        board.store(address, Width::Word, value).unwrap();
    }
    board.finish(0);
    for _ in 0..4 {
        machine.step().unwrap();
    }
    let board = machine.board_mut();
    assert_eq!(board.load(0x1f80_10b8, Width::Word).unwrap() & CHCR_BUSY, 0);
    assert_eq!(board.load(0x1f80_1800, Width::Byte).unwrap() & 0x40, 0);
    assert!(board.ram()[0x2000..0x2800].iter().all(|&byte| byte == 154));
    assert_eq!(board.ram()[0x2800], 0);
}

/// Crate note 19.
#[test]
fn discs_change_under_the_open_lid() {
    let mut machine = turning_disc(vec![data_disc(), data_disc()]);
    assert_eq!(machine.lid(), (false, Some(0)));
    assert!(machine.move_lid(LidAction::Insert(1)).is_err());
    machine.move_lid(LidAction::Open).unwrap();
    assert_eq!(disc_answer(&mut machine).2, [0x11, 0x08]);
    end_answer(&mut machine);
    assert!(machine.move_lid(LidAction::Insert(2)).is_err());
    machine.move_lid(LidAction::Insert(1)).unwrap();
    machine.move_lid(LidAction::Close).unwrap();
    assert_eq!(machine.lid(), (false, Some(1)));
    // The motor starts, and a reset starts it again.
    disc_write(&mut machine, 1, 0x01);
    assert_eq!(disc_answer(&mut machine).2, [0x10]);
    end_answer(&mut machine);
    idle(&mut machine, 34_000_000).unwrap();
    disc_write(&mut machine, 1, 0x01);
    assert_eq!(disc_answer(&mut machine).2, [0x02]);
    machine.reset();
    assert_eq!(machine.lid(), (false, Some(1)));
    assert_eq!(
        machine.board().endpoint.drive.motion(),
        top_psx_cdc::Motion::Stopped
    );
}
