// SPDX-License-Identifier: MPL-2.0
//! The board on the processor's bus. Expected values with a file name come
//! from n64-systemtest.

use top_n64::board::{Board, ProcessorBus};
use top_n64::map::Request;
use top_n64::mi::{Interrupt, Source, mode};
use top_n64::pi::{CartridgeBus, status};
use top_n64::ram::Ram;
use top_n64::si::Activity;
use top_rdp::Opcode;
use top_state::{Pod, Put};
use top_vr4300::{Access, Bus, Cpu, Part, Step};

/// A cartridge with the data of `cart_memory/mod.rs`.
#[derive(Debug, Default)]
struct Cartridge {
    writes: Vec<(u32, u16)>,
}

const DATA: [u16; 12] = [
    0x0123, 0x4567, 0x89ab, 0xcdef, 0x2143, 0x6587, 0x99ba, 0xdcfe, 0xa988, 0x7766, 0x5544, 0x3322,
];

impl CartridgeBus for Cartridge {
    fn read(&mut self, address: u32) -> u16 {
        DATA[(address as usize & 0xff) / 2]
    }

    fn write(&mut self, address: u32, value: u16) {
        self.writes.push((address, value));
    }
}

/// The bytes of a saved layout.
struct Saved(Vec<u8>);

impl Put for Saved {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// A board whose main memory answers.
fn board() -> Board {
    let mut board = Board::new(false);
    board.ram.boot();
    board
}

/// Runs `body` with the bus of a new board.
fn with_bus(body: impl FnOnce(&mut ProcessorBus<'_, Cartridge>)) -> Board {
    let mut board = board();
    let mut cartridge = Cartridge::default();
    body(&mut ProcessorBus::new(&mut board, &mut cartridge, &[]));
    board
}

const DATA_MEMORY: u32 = 0x0400_0000;

#[test]
fn rdram_waits_once_per_line_in_both_directions() {
    with_bus(|bus| {
        let cached = 0xffff_ffff_8000_0000;
        let mut cpu = Cpu::new(0x0b22);
        cpu.registers.pc = cached;
        cpu.registers.set(8, cached + 0x1000);
        cpu.registers.set(9, 0x1234);
        cpu.registers.set(10, cached);
        let words = [
            0xad09_0000, // SW t1, 0(t0)         cold instruction and data
            0x8d0b_0000, // LW t3, 0(t0)         hit after store
            0x8d0c_2000, // LW t4, 0x2000(t0)    dirty conflict
            0xbd58_0000, // CACHE Hit_Write_Back_I, 0(t2)
            0xbd50_0000, // CACHE Hit_Invalidate_I, 0(t2)
            0,           // NOP                  cold instruction again
        ];
        for (word, address) in words.into_iter().zip((0..).step_by(4)) {
            bus.write(address, 4, word);
        }
        bus.write(0x1000, 4, 1);
        bus.write(0x3000, 4, 2);

        assert_eq!(cpu.part(bus), Part::Wait(48));
        assert_eq!(cpu.part(bus), Part::End(Step::Done(41)));
        assert_eq!(cpu.step(bus), Step::Done(2));
        assert_eq!(cpu.registers.get(11), 0x1234);
        assert_eq!(bus.read(0x1000, 4), 1);
        assert_eq!(cpu.part(bus), Part::Wait(40));
        assert_eq!(bus.read(0x1000, 4), 0x1234);
        assert_eq!(cpu.part(bus), Part::End(Step::Done(41)));
        assert_eq!(cpu.registers.get(12), 2);
        assert_eq!(cpu.step(bus), Step::Done(49));
        assert_eq!(cpu.step(bus), Step::Done(1));
        assert_eq!(cpu.step(bus), Step::Done(49));
        assert_eq!((cpu.cp0.count, cpu.cp0.count_phase), (135, true));
    });
}

#[test]
fn only_rdram_line_requests_get_the_line_wait() {
    with_bus(|bus| {
        bus.read_line(0x03ef_ffe0, &mut [0; 4]);
        assert_eq!(bus.clocks(Access::InstructionFill, 0x03ef_ffe0), 48);
        bus.read(0, 4);
        assert_eq!(bus.clocks(Access::Fetch, 0), 0);
        for bytes in [1, 2, 4, 8] {
            bus.write(0, bytes, 0);
            assert_eq!(bus.clocks(Access::Write(bytes), 0), 0);
            bus.read(0, bytes);
            assert_eq!(bus.clocks(Access::Read(bytes), 0), 0);
        }
        bus.read(0x0430_0004, 4);
        assert_eq!(bus.clocks(Access::Read(4), 0x0430_0004), 2);
        bus.read_line(DATA_MEMORY, &mut [0; 2]);
        assert_eq!(bus.clocks(Access::DataFill, DATA_MEMORY), 5);
        assert_eq!(bus.board.stop.request(), Some(Request::LineRead));
    });
}

#[test]
fn narrow_writes_fill_the_word_of_signal_memory() {
    // sp_memory/mod.rs, SH, SB and SD.
    with_bus(|bus| {
        for word in 0..6 {
            bus.write(DATA_MEMORY + 4 * word, 4, 0xdead_beef);
        }
        bus.write(DATA_MEMORY, 2, 0x1234_5678);
        bus.write(DATA_MEMORY + 6, 2, 0x1234_5678);
        assert_eq!(bus.read(DATA_MEMORY, 4), 0x5678_0000);
        assert_eq!(bus.read(DATA_MEMORY + 4, 4), 0x1234_5678);

        for (offset, word) in [
            (0, 0x7800_0000),
            (5, 0x5678_0000),
            (10, 0x3456_7800),
            (15, 0x1234_5678),
        ] {
            bus.write(DATA_MEMORY + offset, 1, 0x1234_5678);
            assert_eq!(bus.read(DATA_MEMORY + (offset & !3), 4), word);
        }

        bus.write(DATA_MEMORY + 16, 8, 0xabcd_ef98_7654_3210);
        assert_eq!(bus.read(DATA_MEMORY + 16, 4), 0xabcd_ef98);
        assert_eq!(bus.read(DATA_MEMORY + 20, 4), 0xdead_beef);
    });
}

#[test]
fn narrow_reads_and_repeats_of_signal_memory() {
    // sp_memory/mod.rs, LB, LH and the range past the end.
    with_bus(|bus| {
        bus.write(DATA_MEMORY, 4, 0x0123_4567);
        bus.write(DATA_MEMORY + 0x1000, 4, 0x89ab_cdef);
        let bytes = [0, 1, 2, 3].map(|offset| bus.read(DATA_MEMORY + offset, 1));
        assert_eq!(bytes, [0x01, 0x23, 0x45, 0x67]);
        let halves = [0, 2].map(|offset| bus.read(DATA_MEMORY + offset, 2));
        assert_eq!(halves, [0x0123, 0x4567]);

        bus.write(DATA_MEMORY + 0x3_e000, 4, 0x7654_3210);
        assert_eq!(bus.read(DATA_MEMORY, 4), 0x7654_3210);
        assert_eq!(bus.read(DATA_MEMORY + 0x1000, 4), 0x89ab_cdef);
    });
}

#[test]
fn narrow_reads_of_the_cartridge_miss_halfwords() {
    // cart_memory/mod.rs, LW, LH and LB.
    with_bus(|bus| {
        let words = [0, 4, 8, 12].map(|offset| bus.read(0x1000_0000 + offset, 4));
        assert_eq!(words, [0x0123_4567, 0x89ab_cdef, 0x2143_6587, 0x99ba_dcfe]);
        let halves = [0, 2, 4, 6, 8, 10, 12, 14].map(|offset| bus.read(0x1000_0000 + offset, 2));
        assert_eq!(
            halves,
            [
                0x0123, 0x89ab, 0x89ab, 0x2143, 0x2143, 0x99ba, 0x99ba, 0xa988
            ]
        );
        let bytes = [0, 1, 2, 3, 4, 5, 6, 7].map(|offset| bus.read(0x1000_0000 + offset, 1));
        assert_eq!(bytes, [0x01, 0x23, 0x89, 0xab, 0x89, 0xab, 0x21, 0x43]);
        // The bus time reaches the processor.
        assert!(bus.clocks(Access::Read(1), 0x1000_0000) > 5);
    });
}

#[test]
fn a_cartridge_write_holds_its_bus() {
    // cart_memory/write.rs, Write64 and Write32 with Read16.
    let mut board = board();
    let mut cartridge = Cartridge::default();
    let mut bus = ProcessorBus::new(&mut board, &mut cartridge, &[]);
    bus.write(0x1000_0000, 8, 0x9876_5432_1af1_231a);
    assert!(bus.cartridge_write.take().is_some());
    bus.write(0x1000_0000, 4, 0x000d_ecaf);
    assert_eq!(bus.cartridge_write, None);
    assert_eq!(bus.read(0x0460_0010, 4), u64::from(status::IO_BUSY));
    assert_eq!(bus.read(0x1000_0000, 2), 0x9876);
    assert_eq!(bus.read(0x1000_0000, 2), 0x0123);
    assert_eq!(
        cartridge.writes,
        [(0x1000_0000, 0x9876), (0x1000_0002, 0x5432)]
    );
}

#[test]
fn requests_without_an_answer_stop_the_processor() {
    let stops = |body: fn(&mut ProcessorBus<'_, Cartridge>)| with_bus(body).stopped();
    assert!(stops(|bus| {
        bus.read(0x8000_0000, 4);
    }));
    assert!(stops(|bus| bus.write(0x0490_0000, 4, 0)));
    assert!(stops(|bus| {
        bus.read(DATA_MEMORY, 8);
    }));
    assert!(stops(|bus| bus.read_line(0x1000_0000, &mut [0; 2])));
    assert!(stops(|bus| bus.write_line(DATA_MEMORY, &[0; 2])));
    assert!(!stops(|bus| {
        bus.write(DATA_MEMORY, 8, 0);
        bus.read_line(0, &mut [0; 4]);
        bus.read(0x100, 8);
    }));
}

#[test]
fn a_stop_keeps_its_cause_and_the_rest_goes_on() {
    let mut board = with_bus(|bus| {
        bus.write(0, 4, 0x55);
        bus.program_counter = 0xffff_ffff_8000_1000;
        bus.read(0x8000_0000, 4);
        // The processor does not get through any more, and the first cause
        // stays.
        bus.program_counter = 0;
        bus.write(4, 4, 0x55);
        assert_eq!(bus.read(DATA_MEMORY, 8), 0);
        bus.write(0x0404_0004, 4, 0);
    });
    assert_eq!(board.stop.program_counter, 0xffff_ffff_8000_1000);
    assert_eq!(board.stop.address, 0x8000_0000);
    assert_eq!(board.stop.request(), Some(Request::Read));
    let mut word = [0; 8];
    Ram::read(&mut board.ram, 0, &mut word);
    assert_eq!(word, [0, 0, 0, 0x55, 0, 0, 0, 0]);

    // A saved state keeps the stop.
    let mut saved = Saved(Vec::new());
    board.stop.put(&mut saved);
    let mut loaded = Board::new(false);
    loaded
        .stop
        .get(&mut saved.0.as_slice())
        .expect("the bytes just written");
    assert_eq!(loaded.stop, board.stop);
    assert!(loaded.stopped());

    // The other units still work.
    board.vi.write(0, 2);
    board.vi.write(6, 525);
    board.vi.write(3, 2);
    assert_eq!(board.vi.next_line(), Interrupt::Raise);
    board.signal.interface.write(3, 7);
    assert!(!board.transfer_signal());
}

#[test]
fn cache_lines_and_the_repeated_write() {
    with_bus(|bus| {
        let line = [0x0011_2233_4455_6677, 0x8899_aabb_ccdd_eeff];
        bus.write_line(0x40, &line);
        let mut read = [0; 2];
        bus.read_line(0x40, &mut read);
        assert_eq!(read, line);
        // A line takes one repeated write, with its last 8 bytes
        // (N64brew, *MIPS Interface*).
        bus.write(0x0430_0000, 4, u64::from(mode::SET_REPEAT | 31));
        bus.write_line(0x80, &line);
        let mut read = [0; 5];
        bus.read_line(0x80, &mut read);
        assert_eq!(read, [line[1], line[1], line[1], line[1], 0]);
    });
}

#[test]
fn pif_memory_and_the_wait_of_a_read() {
    let mut board = board();
    let mut cartridge = Cartridge::default();
    let rom = [0x3c, 0x09, 0x34, 0x00];
    let mut bus = ProcessorBus::new(&mut board, &mut cartridge, &rom);
    assert_eq!(bus.read(0x1fc0_0000, 4), 0x3c09_3400);
    assert_eq!(bus.read(0x1fc0_0004, 4), 0);

    // pif_memory/mod.rs, SH at offset 2.
    bus.write(0x1fc0_07c2, 2, 0x4241_31a2);
    // The second write is lost while the first one goes on.
    bus.write(0x1fc0_07c4, 4, 1);
    assert_eq!(bus.board.si.activity(), Activity::Write);
    assert!(!bus.board.mi.pending(Source::Si));
    assert_eq!(bus.read(0x1fc0_07c0, 4), 0x4241_31a2);
    assert_eq!(bus.board.si.activity(), Activity::Idle);
    assert!(bus.board.mi.pending(Source::Si));
    assert_eq!(bus.read(0x1fc0_07c4, 4), 0);

    // The boot ROM takes a write and drops it.
    bus.write(0x1fc0_0000, 4, 0);
    assert_eq!(bus.board.si.activity(), Activity::Write);
    assert_eq!(bus.read(0x1fc0_0000, 4), 0x3c09_3400);
}

#[test]
fn processor_runs_from_signal_memory() {
    // lui t0, 0xa430; lw t1, 4(t0); lui t2, 0xa000; sw t1, 0x10(t2)
    let program = [0x3c08_a430, 0x8d09_0004, 0x3c0a_a000, 0xad49_0010];
    let mut cpu = Cpu::new(0x0b22);
    cpu.registers.pc = 0xffff_ffff_a400_0040;
    let mut board = with_bus(|bus| {
        for (word, address) in program.into_iter().zip((DATA_MEMORY + 0x40..).step_by(4)) {
            bus.write(address, 4, word);
        }
        for _ in program {
            // Each fetch waits for a register access.
            assert!(matches!(cpu.step(bus), Step::Done(clocks) if clocks > 5));
        }
    });
    let mut word = [0; 4];
    Ram::read(&mut board.ram, 0x10, &mut word);
    assert_eq!(u32::from_be_bytes(word), top_n64::mi::VERSION);
}

#[test]
fn signal_processor_reaches_memory_and_display_processor() {
    let mut board = with_bus(|bus| {
        // One command in data memory, and a program that starts it from
        // there: mtc0 to DP_STATUS, DP_START and DP_END, then break.
        bus.write(DATA_MEMORY, 4, 0x2900_0000);
        for (word, address) in [
            0x3401_0002, // ori at, zero, 2 (set XBUS)
            0x4081_5800, // mtc0 at, DP_STATUS
            0x4080_4000, // mtc0 zero, DP_START
            0x3401_0008, // ori at, zero, 8
            0x4081_4800, // mtc0 at, DP_END
            0x0000_000d, // break
        ]
        .into_iter()
        .zip((DATA_MEMORY + 0x1000..).step_by(4))
        {
            bus.write(address, 4, word);
        }
        assert!(!bus.board.signal_running());
        // Program counter 0, interrupt on break, run.
        bus.write(0x0408_0000, 4, 0);
        bus.write(0x0404_0010, 4, 1 << 8 | 1);
    });
    let mut steps = 0;
    while board.signal_running() {
        board.step_signal();
        steps += 1;
        assert!(steps < 20);
    }
    assert!(board.mi.pending(Source::Sp));
    assert!(matches!(board.step_display(), Some((Opcode::SyncFull, _))));
    assert!(board.step_display().is_none());
    // The machine raises the interrupt when the command's time is over.
    assert!(!board.mi.pending(Source::Dp));
}

#[test]
fn signal_processor_transfer() {
    let mut board = with_bus(|bus| {
        bus.write(0x200, 8, 0x0123_4567_89ab_cdef);
        bus.write(0x0404_0000, 4, 0x1008);
        bus.write(0x0404_0004, 4, 0x200);
        bus.write(0x0404_0008, 4, 7);
        assert_eq!(bus.read(0x0404_0018, 4), 1);
    });
    assert!(!board.transfer_signal());
    assert_eq!(
        board.signal.instructions[8..16],
        [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]
    );
}
