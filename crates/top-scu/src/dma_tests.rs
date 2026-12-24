// SPDX-License-Identifier: MPL-2.0
//! DMA transfers of the SCU User's Manual (ST-097-R5-072694), chapter 2.

use super::dma::DmaBus;
use super::*;

const WORK_RAM: u32 = 0x0600_0000;
const A_BUS: u32 = 0x0200_0000;
const B_BUS: u32 = 0x05C0_0000;

/// 256 bytes in each of three areas. The bytes of work RAM and the A-bus
/// count up from 0 and those of the B-bus are 0.
struct Bus {
    data: [[u8; 256]; 3],
    writes: usize,
}

fn place(address: u32) -> (usize, usize) {
    let area = match address & !0xFF {
        WORK_RAM => 0,
        A_BUS => 1,
        B_BUS => 2,
        _ => panic!("no memory at {address:08X}"),
    };
    (area, (address & 0xFF) as usize)
}

impl Bus {
    fn new() -> Self {
        let count = core::array::from_fn(|at| u8::try_from(at).unwrap_or(0));
        Self {
            data: [count, count, [0; 256]],
            writes: 0,
        }
    }

    fn put(&mut self, address: u32, words: &[u32]) {
        let (area, mut at) = place(address);
        for word in words {
            self.data[area][at..at + 4].copy_from_slice(&word.to_be_bytes());
            at += 4;
        }
    }

    fn bytes(&self, address: u32, count: usize) -> &[u8] {
        let (area, at) = place(address);
        &self.data[area][at..at + count]
    }
}

impl DmaBus for Bus {
    fn read(&mut self, address: u32) -> u32 {
        assert_eq!(address & 3, 0);
        let (area, at) = place(address);
        let d = &self.data[area];
        u32::from_be_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
    }

    fn write(&mut self, address: u32, bytes: &[u8]) {
        let (area, at) = place(address);
        assert!(area != 2 || bytes.len() <= 2 && address & 1 == 0);
        self.data[area][at..at + bytes.len()].copy_from_slice(bytes);
        self.writes += 1;
    }
}

fn scu() -> Scu {
    Scu::new(Config { version: 0 })
}

/// Set the registers of `level`: read, write, count, add, mode.
fn set(chip: &mut Scu, level: u32, values: [u32; 5]) {
    let base = level * reg::LEVEL_STRIDE;
    let offsets = [reg::DNR, reg::DNW, reg::DNC, reg::DNAD, reg::DNMD];
    for (offset, value) in offsets.into_iter().zip(values) {
        chip.write(base + offset, value);
    }
}

fn enable(chip: &mut Scu, level: u32, value: u32) -> Effect {
    chip.write(level * reg::LEVEL_STRIDE + reg::DNEN, value)
}

/// Run every level to its end and count the steps.
fn finish(chip: &mut Scu, bus: &mut Bus) -> usize {
    let mut steps = 0;
    while chip.step_dma(bus).is_some() {
        steps += 1;
        assert!(steps < 1000);
    }
    steps
}

#[test]
fn each_level_copies_and_raises_its_end_interrupt() {
    for (level, source) in [Source::Dma0End, Source::Dma1End, Source::Dma2End]
        .into_iter()
        .enumerate()
    {
        let mut chip = scu();
        let mut bus = Bus::new();
        let number = u32::try_from(level).unwrap_or(0);
        set(&mut chip, number, [A_BUS + 8, B_BUS, 12, 0x101, 7]);
        assert_eq!(enable(&mut chip, number, 0x101), Effect::DmaStart(level));
        assert_eq!(finish(&mut chip, &mut bus), 3);
        assert_eq!(
            bus.bytes(B_BUS, 14),
            [8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 0, 0]
        );
        assert_eq!(chip.state().status, source.bit());
        assert!(!chip.dma_active());
        // Without the update bits the registers keep their values.
        assert_eq!(chip.state().dma[level].read_address, A_BUS + 8);
        assert_eq!(chip.state().dma[level].write_address, B_BUS);
    }
}

#[test]
fn each_start_factor_starts_the_enabled_levels_that_select_it() {
    let factors = [
        Source::VBlankIn,
        Source::VBlankOut,
        Source::HBlankIn,
        Source::Timer0,
        Source::Timer1,
        Source::SoundRequest,
        Source::SpriteDrawEnd,
    ];
    for (mode, factor) in (0..).zip(factors) {
        let mut chip = scu();
        let mut bus = Bus::new();
        set(&mut chip, 0, [WORK_RAM, B_BUS, 4, 0x101, mode]);
        set(&mut chip, 1, [WORK_RAM, B_BUS, 4, 0x101, (mode + 1) % 8]);
        chip.raise(factor);
        assert!(!chip.dma_active(), "level 0 is not enabled");
        assert_eq!(enable(&mut chip, 0, 0x100), Effect::None);
        assert_eq!(enable(&mut chip, 1, 0x100), Effect::None);
        for other in factors.into_iter().filter(|other| *other != factor) {
            chip.raise(other);
        }
        while chip.dma_active() {
            assert_eq!(chip.step_dma(&mut bus), Some(1));
        }
        chip.raise(factor);
        assert_eq!(chip.step_dma(&mut bus), Some(0));
        assert!(!chip.dma_active());
    }
}

#[test]
fn a_zero_count_moves_the_maximum() {
    for (level, units) in [(0, 0x4_0000), (1, 0x400), (2, 0x400)] {
        let mut chip = scu();
        let mut bus = Bus::new();
        // Both addresses stay, so the small memory is enough.
        set(&mut chip, level, [WORK_RAM, B_BUS, 0, 0, 7]);
        enable(&mut chip, level, 0x101);
        for _ in 0..units {
            assert!(chip.dma_active());
            chip.step_dma(&mut bus);
        }
        assert!(!chip.dma_active());
    }
}

#[test]
fn a_higher_level_interrupts_a_lower_one() {
    let mut chip = scu();
    let mut bus = Bus::new();
    set(&mut chip, 0, [WORK_RAM, B_BUS, 8, 0x101, 7]);
    set(&mut chip, 1, [A_BUS, B_BUS + 0x20, 8, 0x101, 7]);
    set(&mut chip, 2, [WORK_RAM, B_BUS + 0x40, 4, 0x101, 7]);
    enable(&mut chip, 0, 0x101);
    // Level 0 operates on the B-bus.
    assert_eq!(chip.read(reg::DSTA), Some(1 << 4 | 1 << 21));
    assert_eq!(chip.step_dma(&mut bus), Some(0));
    enable(&mut chip, 1, 0x101);
    // Level 1 operates on both buses, level 0 is interrupted.
    assert_eq!(chip.read(reg::DSTA), Some(1 << 8 | 1 << 16 | 3 << 20));
    enable(&mut chip, 2, 0x101);
    // Level 1 has not begun, so it waits.
    assert_eq!(
        chip.read(reg::DSTA),
        Some(1 << 12 | 1 << 9 | 1 << 16 | 1 << 21)
    );
    let order: [Option<usize>; 5] = core::array::from_fn(|_| chip.step_dma(&mut bus));
    assert_eq!(order, [Some(2), Some(1), Some(1), Some(0), None]);
    assert_eq!(chip.read(reg::DSTA), Some(0));
}

#[test]
fn a_start_during_a_transfer_is_held_once() {
    let mut chip = scu();
    let mut bus = Bus::new();
    set(&mut chip, 0, [WORK_RAM, B_BUS, 8, 0x101, 2]);
    enable(&mut chip, 0, 0x100);
    for _ in 0..3 {
        chip.h_blank_in();
    }
    assert_eq!(finish(&mut chip, &mut bus), 4);
}

#[test]
fn the_update_bits_move_the_registers_to_the_next_address() {
    for (mode, read, write) in [
        (0x0001_0007, WORK_RAM + 8, B_BUS),
        (0x0000_0107, WORK_RAM, B_BUS + 8),
    ] {
        let mut chip = scu();
        let mut bus = Bus::new();
        set(&mut chip, 0, [WORK_RAM, B_BUS, 8, 0x101, mode]);
        enable(&mut chip, 0, 0x101);
        finish(&mut chip, &mut bus);
        assert_eq!(chip.read(reg::DNR), Some(read));
        assert_eq!(chip.read(reg::DNW), Some(write));
    }
}

#[test]
fn the_write_add_value_applies_to_each_word_of_the_b_bus() {
    // The example of p. 25: one word every 20h bytes.
    let mut chip = scu();
    let mut bus = Bus::new();
    set(&mut chip, 0, [WORK_RAM, B_BUS + 8, 8, 0x105, 7]);
    enable(&mut chip, 0, 0x101);
    finish(&mut chip, &mut bus);
    for (table, expected) in (0..).zip([[0, 1], [2, 3], [4, 5], [6, 7]]) {
        assert_eq!(bus.bytes(B_BUS + 8 + table * 0x20, 2), expected);
    }
    for code in 0..8 {
        let mut bus = Bus::new();
        set(&mut chip, 0, [WORK_RAM, B_BUS, 4, 0x100 | code, 0x107]);
        enable(&mut chip, 0, 0x101);
        finish(&mut chip, &mut bus);
        let add = [0, 2, 4, 8, 16, 32, 64, 128][code as usize];
        assert_eq!(chip.read(reg::DNW), Some(B_BUS + 2 * add));
        assert_eq!(bus.writes, 2);
    }
}

#[test]
fn other_buses_take_long_words_and_no_add_repeats_the_address() {
    let mut chip = scu();
    let mut bus = Bus::new();
    set(&mut chip, 0, [A_BUS + 0x10, WORK_RAM, 8, 0x102, 7]);
    enable(&mut chip, 0, 0x101);
    finish(&mut chip, &mut bus);
    assert_eq!(bus.writes, 2);
    assert_eq!(bus.bytes(WORK_RAM, 8), [16, 17, 18, 19, 20, 21, 22, 23]);
    // Neither address moves: the last word stays.
    set(&mut chip, 0, [A_BUS + 0x20, WORK_RAM, 8, 0, 7]);
    enable(&mut chip, 0, 0x101);
    finish(&mut chip, &mut bus);
    assert_eq!(bus.bytes(WORK_RAM, 8), [32, 33, 34, 35, 20, 21, 22, 23]);
}

#[test]
fn an_odd_count_and_an_odd_address_keep_the_bytes_in_order() {
    let mut chip = scu();
    let mut bus = Bus::new();
    set(&mut chip, 0, [A_BUS + 0x12, B_BUS, 7, 0x101, 7]);
    enable(&mut chip, 0, 0x101);
    finish(&mut chip, &mut bus);
    assert_eq!(bus.bytes(B_BUS, 8), [18, 19, 20, 21, 22, 23, 24, 0]);
}

/// Two entries with 8 and 4 bytes, the second with the end code, then one
/// more table with one entry.
fn table(bus: &mut Bus) {
    bus.put(
        WORK_RAM + 0x40,
        &[
            8,
            B_BUS,
            A_BUS,
            4,
            B_BUS + 0x10,
            (A_BUS + 0x20) | 1 << 31,
            4,
            B_BUS + 0x20,
            (A_BUS + 0x30) | 1 << 31,
        ],
    );
}

#[test]
fn indirect_mode_follows_the_table_to_the_end_code() {
    let mut chip = scu();
    let mut bus = Bus::new();
    table(&mut bus);
    set(&mut chip, 0, [0, WORK_RAM + 0x40, 0, 0x101, 0x0100_0007]);
    enable(&mut chip, 0, 0x101);
    // Two table reads and three units.
    assert_eq!(finish(&mut chip, &mut bus), 5);
    assert_eq!(bus.bytes(B_BUS, 8), [0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(bus.bytes(B_BUS + 0x10, 4), [32, 33, 34, 35]);
    assert_eq!(bus.bytes(B_BUS + 0x20, 4), [0; 4]);
    assert_eq!(chip.state().status, Source::Dma0End.bit());
    assert_eq!(chip.read(reg::DNW), Some(WORK_RAM + 0x40));
}

#[test]
fn the_update_mode_goes_on_with_the_next_table() {
    let mut chip = scu();
    let mut bus = Bus::new();
    table(&mut bus);
    set(&mut chip, 0, [0, WORK_RAM + 0x40, 0, 0x101, 0x0100_0107]);
    enable(&mut chip, 0, 0x101);
    finish(&mut chip, &mut bus);
    assert_eq!(chip.read(reg::DNW), Some(WORK_RAM + 0x58));
    enable(&mut chip, 0, 0x101);
    finish(&mut chip, &mut bus);
    assert_eq!(bus.bytes(B_BUS + 0x20, 4), [48, 49, 50, 51]);
    assert_eq!(chip.read(reg::DNW), Some(WORK_RAM + 0x64));
}

#[test]
fn a_forced_stop_ends_every_level_without_an_interrupt() {
    let mut chip = scu();
    let mut bus = Bus::new();
    set(&mut chip, 0, [WORK_RAM, B_BUS, 16, 0x101, 7]);
    enable(&mut chip, 0, 0x101);
    chip.step_dma(&mut bus);
    assert_eq!(chip.write(reg::DSTP, 1), Effect::DmaStop);
    assert_eq!(chip.step_dma(&mut bus), None);
    assert_eq!(chip.state().status, 0);
}

/// A copy made through the savestate path.
fn reload(chip: &Scu) -> Scu {
    let mut scalars = ScuState::power_on();
    chip.save_scalars(&mut scalars);
    let mut copy = scu();
    assert!(Scu::validate(&scalars, copy.config()).is_ok());
    copy.load_scalars(&scalars);
    copy
}

#[test]
fn a_savestate_at_any_step_continues_with_the_same_result() {
    let start = || {
        let mut chip = scu();
        let mut bus = Bus::new();
        table(&mut bus);
        set(&mut chip, 0, [0, WORK_RAM + 0x40, 0, 0x101, 0x0100_0107]);
        set(&mut chip, 2, [WORK_RAM, B_BUS + 0x30, 6, 0x101, 7]);
        enable(&mut chip, 0, 0x101);
        chip.step_dma(&mut bus);
        enable(&mut chip, 2, 0x101);
        // A DSP loop with a transfer in progress: LOP 3, DMA, LPS, ADD.
        for word in [0xA800_0003, 0xC000_8001, 0xE800_0000, 0x1000_0000] {
            chip.write(reg::PPD, word);
        }
        chip.write(reg::PPAF, dsp::control::EXECUTE | dsp::control::LOAD);
        chip.write(reg::T1MD, 1);
        chip.write(reg::T1S, 9);
        chip.h_blank_in();
        (chip, bus)
    };
    let step = |chip: &mut Scu, bus: &mut Bus| {
        chip.step_dma(bus);
        chip.step_dsp();
        chip.advance_timer1(1);
    };
    let (mut expected, mut expected_bus) = start();
    for _ in 0..12 {
        step(&mut expected, &mut expected_bus);
    }
    for cut in 0..12 {
        let (mut chip, mut bus) = start();
        for _ in 0..cut {
            step(&mut chip, &mut bus);
        }
        let mut copy = reload(&chip);
        for _ in cut..12 {
            step(&mut copy, &mut bus);
        }
        assert_eq!(copy.state(), expected.state(), "cut at {cut}");
        assert_eq!(bus.data, expected_bus.data, "cut at {cut}");
    }
}

#[test]
fn only_a_transfer_between_the_outer_buses_leaves_the_processor_bus() {
    let on_cpu_bus = |read: u32, write: u32, mode: u32| {
        let mut scu = Scu::new(Config { version: 0 });
        assert!(!scu.dma_active() && !scu.dma_on_cpu_bus());
        scu.write(reg::DNR, read);
        scu.write(reg::DNW, write);
        scu.write(reg::DNC, 8);
        scu.write(reg::DNMD, mode);
        scu.write(reg::DNEN, 0x101);
        assert!(scu.dma_active());
        scu.dma_on_cpu_bus()
    };
    assert!(on_cpu_bus(WORK_RAM, B_BUS, 7));
    assert!(on_cpu_bus(A_BUS, WORK_RAM, 7));
    assert!(!on_cpu_bus(A_BUS, B_BUS, 7));
    // An indirect level first reads its table, at the write address.
    assert!(on_cpu_bus(0, WORK_RAM, 7 | 1 << 24));
    assert!(!on_cpu_bus(0, A_BUS, 7 | 1 << 24));
}
