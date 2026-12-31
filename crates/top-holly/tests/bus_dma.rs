// SPDX-License-Identifier: MPL-2.0
//! DMA of the G1, G2 and graphics interfaces. The set-up sequences are those
//! of the system architecture manual, §2.6.3, §2.6.6 and §2.6.9.
use top_holly::bus_dma::{BusDma, Channel, Move, UNIT};
use top_holly::sb::{Interrupts, SB_G2DTEXT, SB_ISTERR, SB_ISTNRM, SB_PDTNRM, error, normal};

const G2: u32 = 0x400;
const GRAPHICS: u32 = 0x800;
/// Registers of a channel.
const DEVICE: u32 = 0x00;
const MEMORY: u32 = 0x04;
const LENGTH: u32 = 0x08;
const DIRECTION: u32 = 0x0C;
const TRIGGER: u32 = 0x10;
const ENABLE: u32 = 0x14;
const START: u32 = 0x18;
const SUSPEND: u32 = 0x1C;

#[derive(Default)]
struct Bench {
    dma: BusDma,
    irq: Interrupts,
}

impl Bench {
    /// All of main memory is allowed.
    fn open() -> Self {
        let mut bench = Self::default();
        bench.write(0x0B8, 0x8843_007F);
        bench.write(0x4BC, 0x4659_007F);
        bench.write(0x880, 0x6702_007F);
        bench
    }
    fn write(&mut self, offset: u32, value: u32) {
        self.dma.write(offset, value, &mut self.irq);
    }
    fn set(&mut self, block: u32, registers: &[(u32, u32)]) {
        for &(register, value) in registers {
            self.write(block + register, value);
        }
    }
    fn read(&self, offset: u32) -> u32 {
        self.dma.read(offset).expect("a register")
    }
    /// Runs a channel until it stops. Gives the first and the last move, and
    /// how many there were.
    fn run(&mut self, channel: Channel) -> Option<(Move, Move, u32)> {
        let first = self.dma.next(channel)?;
        let (mut last, mut count) = (first, 0);
        while let Some(step) = self.dma.next(channel) {
            last = step;
            count += 1;
            self.dma.moved(channel, &mut self.irq);
        }
        Some((first, last, count))
    }
    /// The status bits of normal and error interrupts, without the summary.
    /// Clears them.
    fn raised(&mut self) -> (u32, u32) {
        let normal = self.irq.read(SB_ISTNRM).expect("a register") & 0x3FFF_FFFF;
        let error = self.irq.read(SB_ISTERR).expect("a register");
        self.irq.write(SB_ISTNRM, u32::MAX);
        self.irq.write(SB_ISTERR, u32::MAX);
        (normal, error)
    }
}

const fn to(device: u32, memory: u32, to_memory: bool) -> Move {
    Move {
        device,
        memory,
        to_memory,
    }
}

/// Example 1 of §2.6.6, up to the enable.
const EXAMPLE: [(u32, u32); 7] = [
    (ENABLE, 0),
    (DEVICE, 0x0080_0000),
    (MEMORY, 0x0C00_1000),
    (LENGTH, 0x40),
    (DIRECTION, 1),
    (TRIGGER, 0),
    (ENABLE, 1),
];

#[test]
fn wave_memory_to_main_memory_and_back() {
    let mut bench = Bench::open();
    bench.set(G2, &EXAMPLE);
    assert_eq!(bench.dma.next(Channel::Sound), None);
    bench.write(G2 + START, 1);
    assert_eq!(bench.read(G2 + START), 1);
    let ends = (
        to(0x0080_0000, 0x0C00_1000, true),
        to(0x0080_0020, 0x0C00_1020, true),
        2,
    );
    assert_eq!(bench.run(Channel::Sound), Some(ends));
    assert_eq!(bench.raised(), (1 << normal::AICA_DMA_DONE, 0));
    // The channel stays enabled, and the registers keep their values.
    assert_eq!((bench.read(G2 + START), bench.read(G2 + ENABLE)), (0, 1));
    assert_eq!(bench.read(G2 + MEMORY), 0x0C00_1000);
    // Example 2: only the device address and the direction change.
    bench.set(
        G2,
        &[
            (ENABLE, 0),
            (DEVICE, 0x0080_0040),
            (DIRECTION, 0),
            (ENABLE, 1),
            (START, 1),
        ],
    );
    let first = to(0x0080_0040, 0x0C00_1000, false);
    assert_eq!(bench.dma.next(Channel::Sound), Some(first));
}

#[test]
fn g2_settings_count_only_while_the_channel_is_disabled() {
    let mut bench = Bench::open();
    bench.set(G2, &EXAMPLE);
    bench.set(G2, &[(MEMORY, 0x0C00_8000), (START, 1)]);
    let first = to(0x0080_0000, 0x0C00_1000, true);
    assert_eq!(bench.dma.next(Channel::Sound), Some(first));
}

#[test]
fn each_g2_channel_has_its_own_registers_and_interrupts() {
    let channels = [Channel::External1, Channel::External2, Channel::Debug];
    for (number, channel) in (1..).zip(channels) {
        let mut bench = Bench::open();
        let block = G2 + number * 0x20;
        // Wave memory belongs to the first channel only.
        bench.set(block, &EXAMPLE);
        let illegal = 1 << (error::G2_ILLEGAL_ADDRESS_FIRST + number);
        assert_eq!(bench.raised(), (0, illegal));
        // Bit 31 of the length disables the channel at the end.
        bench.set(
            block,
            &[
                (ENABLE, 0),
                (DEVICE, 0x0100_0000),
                (LENGTH, 0x8000_0020),
                (ENABLE, 1),
                (START, 1),
            ],
        );
        assert_eq!(bench.run(channel).map(|run| run.2), Some(1));
        let done = 1 << (normal::AICA_DMA_DONE + number);
        assert_eq!(bench.raised(), (done, 0));
        assert_eq!(bench.read(block + ENABLE), 0);
    }
}

#[test]
fn the_protection_needs_its_key_and_stops_a_transfer() {
    let mut bench = Bench::default();
    bench.set(G2, &EXAMPLE);
    let illegal = 1 << error::G2_ILLEGAL_ADDRESS_FIRST;
    assert_eq!(bench.raised(), (0, illegal), "closed after a reset");
    bench.write(G2 + START, 1);
    assert_eq!(bench.raised(), (0, illegal));
    assert_eq!(bench.read(G2 + START), 0);
    // The wrong key, then only the first MiB of main memory.
    bench.write(0x4BC, 0x8843_007F);
    bench.set(G2, &EXAMPLE);
    assert_eq!(bench.raised(), (0, illegal));
    bench.write(0x4BC, 0x4659_4040);
    bench.set(G2, &EXAMPLE);
    assert_eq!(bench.raised(), (0, 0));
    bench.set(G2, &[(ENABLE, 0), (MEMORY, 0x0C0F_FFE0)]);
    bench.set(G2, &[(ENABLE, 1), (START, 1)]);
    assert_eq!(bench.run(Channel::Sound).map(|run| run.2), Some(1));
    assert_eq!(bench.raised(), (0, 1 << error::G2_DMA_OVERRUN_FIRST));
}

#[test]
fn drive_to_main_memory() {
    let mut bench = Bench::open();
    // 16 sectors to the start of main memory.
    let setup = [
        (MEMORY, 0x0C00_0000),
        (LENGTH, 0x8000),
        (DIRECTION, 1),
        (ENABLE, 1),
        (START, 1),
    ];
    bench.set(0, &setup);
    assert!(bench.dma.busy(Channel::Drive));
    for _ in 0..3 {
        bench.dma.moved(Channel::Drive, &mut bench.irq);
    }
    assert_eq!((bench.read(0x0F4), bench.read(0x0F8)), (0x0C00_0060, 0x60));
    let run = bench.run(Channel::Drive).expect("it still runs");
    assert_eq!(run.1, to(0, 0x0C00_7FE0, true));
    assert_eq!(run.2, 0x8000 / UNIT - 3);
    assert_eq!(bench.raised(), (1 << normal::GD_DMA_DONE, 0));
    assert_eq!(bench.read(ENABLE), 1);
    // A write of a wrong address, and the start, raise the error. The start
    // also disables the channel.
    bench.write(MEMORY, 0);
    assert_eq!(bench.raised(), (0, 1 << error::G1_ILLEGAL_ADDRESS));
    bench.write(START, 1);
    assert_eq!(bench.raised(), (0, 1 << error::G1_ILLEGAL_ADDRESS));
    assert_eq!((bench.read(START), bench.read(ENABLE)), (0, 0));
}

#[test]
fn palette_transfer_by_the_graphics_channel() {
    let mut bench = Bench::open();
    let setup = [
        (MEMORY, 0x0C00_2000),
        (DEVICE, 0x005F_9000),
        (LENGTH, 0x1000),
        (DIRECTION, 0),
        (TRIGGER, 0),
        (ENABLE, 1),
    ];
    bench.set(GRAPHICS, &setup);
    assert_eq!(bench.raised(), (0, 0));
    bench.write(GRAPHICS + START, 1);
    let ends = (
        to(0x005F_9000, 0x0C00_2000, false),
        to(0x005F_9FE0, 0x0C00_2FE0, false),
        128,
    );
    assert_eq!(bench.run(Channel::Graphics), Some(ends));
    assert_eq!(bench.raised(), (1 << normal::PVR_DMA_DONE, 0));
    // The device address alone can raise the error.
    bench.write(GRAPHICS + DEVICE, 0x0080_0000);
    assert_eq!(bench.raised(), (0, 1 << error::PVR_ILLEGAL_ADDRESS));
}

#[test]
fn a_length_of_zero_is_the_maximum() {
    let mut bench = Bench::open();
    bench.set(G2, &EXAMPLE);
    bench.set(G2, &[(ENABLE, 0), (LENGTH, 0), (ENABLE, 1), (START, 1)]);
    // Main memory has images for 64 MiB, so the 32 MiB fit.
    let run = bench.run(Channel::Sound).expect("it runs");
    assert_eq!(run.2, 0x0200_0000 / UNIT);
}

/// §8.4.1.3: `SB_GDLEN` counts bytes, and the basic unit is 32 bytes.
#[test]
fn an_uneven_drive_length_ends_in_a_whole_unit() {
    const MOST: u32 = 0x0200_0000 / UNIT;
    let lengths = [
        (0, 0x0200_0000, MOST),
        (1, 1, 1),
        (31, 31, 1),
        (32, 32, 1),
        (33, 33, 2),
        (0x01FF_FFE0, 0x01FF_FFE0, MOST - 1),
        (0x01FF_FFE1, 0x01FF_FFE1, MOST),
        (0x01FF_FFFF, 0x01FF_FFFF, MOST),
        // Bits 31 to 25 are reserved.
        (0xFE00_0021, 33, 2),
    ];
    for (written, length, units) in lengths {
        let mut bench = Bench::open();
        assert_eq!(bench.dma.unit_length(Channel::Drive), 0);
        let setup = [
            (MEMORY, 0x0C00_0000),
            (LENGTH, written),
            (DIRECTION, 1),
            (ENABLE, 1),
            (START, 1),
        ];
        bench.set(0, &setup);
        assert_eq!(bench.read(LENGTH), written & 0x01FF_FFFF, "{written:x}");
        let (mut covered, mut count) = (0, 0);
        while let Some(step) = bench.dma.next(Channel::Drive) {
            assert_eq!(step.memory, 0x0C00_0000 + count * UNIT);
            covered += bench.dma.unit_length(Channel::Drive);
            count += 1;
            bench.dma.moved(Channel::Drive, &mut bench.irq);
            assert!(bench.dma.is_valid());
        }
        assert_eq!((covered, count), (length, units), "{written:x}");
        assert_eq!(bench.dma.unit_length(Channel::Drive), 0);
        assert_eq!(bench.raised(), (1 << normal::GD_DMA_DONE, 0));
        // The counter has no bit for 32 MiB.
        assert_eq!(bench.read(0x0F8), (units * UNIT) & 0x01FF_FFE0);
        assert_eq!(bench.read(LENGTH), written & 0x01FF_FFFF, "{written:x}");
    }
}

/// §8.4.1.4 and §8.4.1.5: these lengths count units, bits 4 to 0 are reserved.
#[test]
fn the_other_lengths_have_no_bits_below_a_unit() {
    let mut bench = Bench::open();
    bench.set(G2, &EXAMPLE);
    bench.set(G2, &[(ENABLE, 0), (LENGTH, 0x5F), (ENABLE, 1), (START, 1)]);
    assert_eq!(bench.read(G2 + LENGTH), 0x40);
    assert_eq!(bench.dma.unit_length(Channel::Sound), UNIT);
    assert_eq!(bench.run(Channel::Sound).map(|run| run.2), Some(2));
    let setup = [
        (MEMORY, 0x0C00_2000),
        (DEVICE, 0x005F_9000),
        (LENGTH, 0x5F),
        (DIRECTION, 0),
        (ENABLE, 1),
        (START, 1),
    ];
    bench.set(GRAPHICS, &setup);
    assert_eq!(bench.read(GRAPHICS + LENGTH), 0x40);
    assert_eq!(bench.run(Channel::Graphics).map(|run| run.2), Some(2));
}

#[test]
fn interrupts_start_a_transfer() {
    let mut bench = Bench::open();
    bench.set(G2, &EXAMPLE);
    bench.set(G2, &[(ENABLE, 0), (TRIGGER, 2), (ENABLE, 1), (START, 1)]);
    assert!(!bench.dma.busy(Channel::Sound), "not by the processor");
    // The interrupt line of the sound chip.
    assert!(bench.dma.write_select(SB_G2DTEXT, 2));
    bench.dma.interrupted([u32::MAX, 1], &mut bench.irq);
    assert!(!bench.dma.busy(Channel::Sound));
    bench.dma.interrupted([0, 2], &mut bench.irq);
    assert!(bench.dma.busy(Channel::Sound));

    let setup = [
        (MEMORY, 0x0C00_0000),
        (DEVICE, 0x0400_0000),
        (LENGTH, 0x20),
        (TRIGGER, 1),
        (ENABLE, 1),
    ];
    bench.set(GRAPHICS, &setup);
    assert!(bench.dma.write_select(SB_PDTNRM, 1 << normal::VBLANK_IN));
    assert_eq!(bench.dma.read_select(SB_PDTNRM), Some(8));
    bench.dma.interrupted([8, 0], &mut bench.irq);
    assert!(bench.dma.busy(Channel::Graphics));
}

#[test]
fn suspend_request_line_and_abort() {
    let mut bench = Bench::open();
    bench.set(G2, &EXAMPLE);
    bench.set(G2, &[(ENABLE, 0), (TRIGGER, 5), (ENABLE, 1), (START, 1)]);
    let first = bench.dma.next(Channel::Sound);
    assert!(first.is_some());
    assert_eq!(bench.read(G2 + SUSPEND), 0x20);
    bench.write(G2 + SUSPEND, 1);
    assert_eq!(bench.dma.next(Channel::Sound), None);
    assert_eq!(bench.read(G2 + SUSPEND), 0x30);
    bench.write(G2 + SUSPEND, 0);
    bench.dma.set_request(Channel::Sound, false);
    assert_eq!(bench.dma.next(Channel::Sound), None);
    assert_eq!(bench.read(G2 + SUSPEND), 0);
    bench.dma.set_request(Channel::Sound, true);
    assert_eq!(bench.dma.next(Channel::Sound), first);
    // The counters, then the abort: no interrupt.
    bench.dma.moved(Channel::Sound, &mut bench.irq);
    let counters = [0x4C0, 0x4C4, 0x4C8].map(|offset| bench.read(offset));
    assert_eq!(counters, [0x0080_0020, 0x0C00_1020, 0x20]);
    bench.write(G2 + ENABLE, 0);
    assert_eq!((bench.read(G2 + START), bench.read(0x4C8)), (0, 0x40));
    assert_eq!(bench.raised(), (0, 0));
}

#[test]
fn version_time_outs_and_gaps() {
    let mut bench = Bench::default();
    assert_eq!((bench.read(0x480), bench.read(0x490)), (0x12, 0x3FF));
    bench.write(0x494, 0xFFFF);
    bench.write(0x49C, 0x1FF);
    assert_eq!((bench.read(0x494), bench.read(0x49C)), (0xFFF, 0xFF));
    // Write only, or not there.
    for offset in [0x000, 0x010, 0x01C, 0x0B8, 0x4BC, 0x81C, 0x880, 0x4CC] {
        assert_eq!(bench.dma.read(offset), None, "{offset:x}");
    }
}
