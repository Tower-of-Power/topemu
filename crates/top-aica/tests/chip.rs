// SPDX-License-Identifier: MPL-2.0
//! The whole sound chip, driven through its registers.
use top_aica::SOUND_RAM_LEN;
use top_aica::chip::Chip;
use top_aica::common::{ARM_CLEAR, ARM_RESET_PENDING, DMA_LENGTH, TIMER_A};
use top_aica::common::{ARM_RESET, DMA_MEMORY_HIGH, MASTER, MONITOR_ENVELOPE};
use top_aica::common::{MONITOR_POSITION, MONITOR_SELECT, RING_BUFFER};
use top_aica::{Effect, Interrupt, Side};

const EXECUTE: u16 = 1 << 15;
const KEY_ON: u16 = 1 << 14;
const LOOP: u16 = 1 << 9;
const FILTER_OFF: u16 = 1 << 5;
const LOUD: i16 = 0x4000;

struct Bench {
    chip: Chip,
    memory: Vec<u8>,
}

impl Bench {
    /// Sound memory full of one value; slot 5 plays it at full level.
    fn new() -> Self {
        let mut bench = Self {
            chip: Chip::RESET,
            memory: LOUD.to_le_bytes().repeat(SOUND_RAM_LEN as usize / 2),
        };
        for (offset, value) in [
            (MASTER, 0xF),
            (0x28C, 8),
            // The attack takes no time; then the level stays.
            (0x290, 31),
            (0x294, (0xF << 10) | (31 << 5) | 31),
            (0x2A4, 0xF << 8),
            // Bypass the low-pass filter so baseline chip tests observe raw samples.
            (0x2A8, FILTER_OFF),
            (0x280, KEY_ON | LOOP),
        ] {
            bench.write(offset, value);
        }
        bench
    }
    fn write(&mut self, offset: u32, value: u16) -> Effect {
        self.chip.write(Side::Main, offset, value, &self.memory)
    }
    fn arm_byte(&mut self, offset: u32, byte: u8) -> Effect {
        self.chip.write_arm_byte(offset, byte, &self.memory)
    }
    fn read(&mut self, offset: u32) -> u16 {
        self.chip.read(Side::Main, offset)
    }
    fn sample(&mut self) -> [i16; 2] {
        self.chip.sample([0; 2], &mut self.memory[..])
    }
    fn samples(&mut self, count: usize) -> [i16; 2] {
        (0..count).fold([0; 2], |_, _| self.sample())
    }
    /// Starts through a slot that does not play itself.
    fn start(&mut self) {
        self.write(0x1F80, EXECUTE);
    }
}

#[test]
fn arm_byte_writes_preserve_the_other_latched_byte() {
    let mut bench = Bench::new();
    bench.arm_byte(MASTER + 1, 0x83);
    bench.arm_byte(MASTER, 7);
    assert_eq!(bench.chip.common.master, 0x8307);
    assert_eq!(bench.chip.read(Side::Arm, MASTER), 0);

    bench.write(TIMER_A, 0x0301);
    bench.samples(8);
    bench.arm_byte(TIMER_A + 1, 5);
    assert_eq!(bench.chip.common.timers[0], 0x0502);
    bench.arm_byte(TIMER_A, 9);
    assert_eq!(bench.chip.common.timers[0], 0x0509);
}

#[test]
fn arm_byte_stores_do_not_replay_commands_or_acknowledge_reads() {
    let mut bench = Bench::new();
    bench.start();
    bench.samples(12);
    bench.write(MONITOR_SELECT, 5 << 8);
    bench.arm_byte(MONITOR_ENVELOPE, 0);
    assert_eq!(bench.read(MONITOR_ENVELOPE) >> 15, 1);

    assert_eq!(bench.arm_byte(DMA_LENGTH, 0x21), Effect::StartDma);
    bench.chip.common.dma_done();
    assert_eq!(bench.arm_byte(DMA_LENGTH + 1, 0x80), Effect::None);
    assert_eq!(bench.chip.common.dma[3], 0x8020);
    let pending = bench.chip.common.arm_pending;
    assert_ne!(pending & Interrupt::DmaEnd.mask(), 0);
    bench.arm_byte(ARM_RESET_PENDING + 1, 0);
    assert_eq!(bench.chip.common.arm_pending, pending);
    bench.arm_byte(ARM_CLEAR + 1, 1);
    bench.arm_byte(ARM_CLEAR, 1);
    assert!(bench.chip.common.main_write_only);
    let before = bench.chip;
    bench.arm_byte(MASTER + 2, 0);
    bench.arm_byte(MASTER + 3, 0);
    assert_eq!(bench.chip, before);
}

#[test]
fn a_slot_plays_after_key_on_execute_of_any_slot() {
    let mut bench = Bench::new();
    assert_eq!(bench.samples(4), [0, 0]);
    bench.start();
    assert_eq!(bench.samples(4), [LOUD; 2]);
    // The execute bit is not kept.
    assert_eq!((bench.read(0x1F80), bench.read(0x280)), (0, KEY_ON | LOOP));
    // Key off, at the fastest release.
    bench.write(0x280, EXECUTE | LOOP);
    assert_eq!(bench.samples(2000), [0, 0]);
}

#[test]
fn the_monitor_shows_the_chosen_slot() {
    let mut bench = Bench::new();
    bench.start();
    bench.samples(3);
    bench.write(MONITOR_SELECT, 5 << 8);
    let position = bench.read(MONITOR_POSITION);
    bench.sample();
    assert_eq!(bench.read(MONITOR_POSITION), position + 1);
    // Past the loop end at 8, the flag shows once.
    bench.samples(9);
    let first = bench.read(MONITOR_ENVELOPE);
    assert_eq!((first >> 15, first & 0x3FF), (1, 0));
    assert_eq!(bench.read(MONITOR_ENVELOPE) >> 15, 0);
    // A silent slot is in release, at the highest attenuation.
    bench.write(MONITOR_SELECT, 6 << 8);
    assert_eq!(bench.read(MONITOR_ENVELOPE), (3 << 13) | 0x3FF);
}

#[test]
fn peeking_either_monitor_preserves_the_guest_loop_latch() {
    let mut bench = Bench::new();
    bench.start();
    bench.samples(12);
    for envelope in [0, 0x4000] {
        bench.write(MONITOR_SELECT, envelope | (5 << 8));
        let before = bench.chip;
        let value = bench.chip.peek(Side::Arm, MONITOR_ENVELOPE);
        assert_eq!(value >> 15, 1);
        assert_eq!(bench.chip.peek(Side::Main, MONITOR_ENVELOPE), value);
        assert_eq!(bench.chip, before);
    }
    let value = bench.chip.peek(Side::Arm, MONITOR_ENVELOPE);
    assert_eq!(bench.chip.read(Side::Arm, MONITOR_ENVELOPE), value);
    assert_eq!(bench.read(MONITOR_ENVELOPE), value & 0x7FFF);
}

#[test]
fn an_effect_passes_through_the_dsp() {
    let mut bench = Bench::new();
    // Direct send off; to input 2 of the DSP at full level.
    for (offset, value) in [
        (0x2A4, 0),
        (0x2A0, 0xF2),
        // Input 2 times a half, then to output 1.
        (0x3000, 0x4000),
        (0x3404, (1 << 15) | (1 << 13) | (0x22 << 7)),
        (0x3408, 1 << 1),
        (0x3418, (1 << 12) | (1 << 8)),
        // Output 1 in full, the left side only.
        (0x2004, 0x0F1F),
    ] {
        bench.write(offset, value);
    }
    assert_eq!(bench.read(0x2004), 0x0F1F);
    bench.start();
    assert_eq!(bench.samples(4), [LOUD / 2, 0]);
}

#[test]
fn the_disc_drive_has_its_own_level() {
    let mut bench = Bench::new();
    let play = |bench: &mut Bench| bench.chip.sample([0x100, 0x200], &mut bench.memory[..]);
    assert_eq!(play(&mut bench), [0, 0]);
    bench.write(0x2040, 0x0F1F);
    bench.write(0x2044, 0x0F0F);
    assert_eq!(play(&mut bench), [0x100, 0x200]);
}

#[test]
fn the_memory_can_be_closed_to_slots_and_dsp() {
    let mut bench = Bench::new();
    bench.write(DMA_MEMORY_HIGH, 1 << 1);
    bench.start();
    assert_eq!(bench.samples(4), [0, 0]);
    // The DSP writes zero, as a linear sample, at the start of the ring.
    bench.write(RING_BUFFER, 0);
    bench.write(0x3418, 1 << 14);
    bench.write(0x341C, 1 << 15);
    bench.write(DMA_MEMORY_HIGH, 1);
    bench.samples(3);
    assert!(
        bench
            .memory
            .iter()
            .skip(1)
            .step_by(2)
            .all(|&byte| byte == 0x40)
    );
    bench.write(DMA_MEMORY_HIGH, 0);
    bench.sample();
    let changed = bench
        .memory
        .iter()
        .skip(1)
        .step_by(2)
        .filter(|&&byte| byte == 0);
    assert_eq!(changed.count(), 1);
}

#[test]
fn common_registers_and_their_effects_stay_reachable() {
    let mut bench = Bench::new();
    assert_eq!(bench.write(ARM_RESET, 0), Effect::ReleaseArm);
    bench.sample();
    let pending = bench.chip.common.main_pending;
    assert_ne!(pending & Interrupt::Sample.mask(), 0);
    // Between the blocks there is nothing.
    for offset in [0x48, 0x2048, 0x27FC, 0x2D08, 0x3C00, 0x45C8, 0x7FFC] {
        assert_eq!(bench.write(offset, 0xFFFF), Effect::None);
        assert_eq!(bench.read(offset), 0, "{offset:x}");
    }
}
