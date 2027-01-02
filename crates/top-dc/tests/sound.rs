// SPDX-License-Identifier: MPL-2.0
//! The sound chip with its processor, which runs small programs from the
//! sound memory.
use top_aica::common::{
    ARM_ENABLE, ARM_LEVEL, ARM_RESET, DMA_LENGTH, DMA_MEMORY_HIGH, DMA_MEMORY_LOW, DMA_REGISTER,
    MASTER,
};
use top_aica::{Interrupt, SOUND_RAM_LEN};
use top_dc::Sound;

/// Where the programs leave their result.
const RESULT: u32 = 0x1000;
/// `B .`
const STOP: u32 = 0xEAFF_FFFE;

struct Bench {
    sound: Sound,
    memory: Vec<u8>,
}

impl Bench {
    fn new(program: &[(u32, &[u32])]) -> Self {
        let mut bench = Self {
            sound: Sound::RESET,
            memory: vec![0; SOUND_RAM_LEN as usize],
        };
        for &(address, words) in program {
            for (at, word) in (address..).step_by(4).zip(words) {
                bench.set_word(at, *word);
            }
        }
        bench
    }
    fn set_word(&mut self, address: u32, word: u32) {
        for (at, byte) in (address..).zip(word.to_le_bytes()) {
            self.sound.write_memory(at, byte, &mut self.memory[..]);
        }
    }
    fn word(&self, address: u32) -> u32 {
        let byte = |lane| self.sound.read_memory(address + lane, &self.memory);
        u32::from_le_bytes([0, 1, 2, 3].map(byte))
    }
    fn write(&mut self, offset: u32, value: u16) {
        self.sound.write(offset, value, &mut self.memory[..]);
    }
    fn run(&mut self, samples: usize) {
        for _ in 0..samples {
            self.sound.sample([0; 2], &mut self.memory[..]);
        }
    }
}

/// Counts in a loop of 1 + 2 + 3 clocks.
const COUNT: [u32; 4] = [
    0xE3A0_0A01, // MOV r0,#0x1000
    0xE281_1001, // ADD r1,r1,#1
    0xE580_1000, // STR r1,[r0]
    0xEAFF_FFFC, // B to the ADD
];

#[test]
fn the_processor_runs_512_clocks_for_each_sample() {
    let mut bench = Bench::new(&[(0, &COUNT)]);
    bench.run(3);
    assert_eq!(bench.word(RESULT), 0, "held after the reset");
    bench.write(ARM_RESET, 0);
    bench.run(100);
    let count = bench.word(RESULT);
    // The start and the first instruction take a few clocks.
    let loops = 100 * 512 / 6;
    assert!((loops - 2..=loops).contains(&count), "{count}");
    // Held again: it stops, and later starts from the beginning.
    bench.write(ARM_RESET, 1);
    bench.run(1);
    assert_eq!(bench.word(RESULT), count);
    bench.write(ARM_RESET, 0);
    bench.run(1);
    assert!((83..=85).contains(&bench.word(RESULT)));
}

#[test]
fn a_chip_interrupt_reaches_the_processor() {
    let start = [
        0xE10F_0000, // MRS r0,CPSR
        0xE3C0_0040, // BIC r0,r0,#0x40
        0xE129_F000, // MSR CPSR,r0
        STOP,
    ];
    let handler = [
        0xE288_8001, // ADD r8,r8,#1
        0xE3A0_9A01, // MOV r9,#0x1000
        0xE589_8000, // STR r8,[r9]
        0xE3A0_A880, // MOV r10,#0x800000
        0xE28A_BB0A, // ADD r11,r10,#0x2800
        0xE3E0_C000, // MVN r12,#0
        0xE58B_C0A4, // STR r12,[r11,#0xA4]: nothing pending
        0xE3A0_C001, // MOV r12,#1
        0xE58B_C504, // STR r12,[r11,#0x504]: end of the interrupt
        0xE25E_F004, // SUBS pc,lr,#4
    ];
    let mut bench = Bench::new(&[
        (0x00, &[0xEA00_0006]), // B 0x20
        (0x1C, &[0xEA00_0007]), // B 0x40
        (0x20, &start),
        (0x40, &handler),
    ]);
    bench.write(ARM_ENABLE, Interrupt::Sample.mask());
    bench.write(ARM_LEVEL, 0x80);
    bench.write(ARM_RESET, 0);
    // The end of each sample interrupts the next one.
    bench.run(10);
    assert_eq!(bench.word(RESULT), 9);
}

#[test]
fn the_processor_reaches_single_register_bytes() {
    let mut bench = Bench::new(&[(
        0,
        &[
            0xE3A0_0880, // MOV r0,#0x800000
            0xE3A0_1012, // MOV r1,#0x12
            0xE5C0_1005, // STRB r1,[r0,#5]
            0xE5D0_2005, // LDRB r2,[r0,#5]
            0xE3A0_3A01, // MOV r3,#0x1000
            0xE583_2000, // STR r2,[r3]
            STOP,
        ],
    )]);
    bench.write(0x04, 0x3456);
    bench.write(ARM_RESET, 0);
    bench.run(1);
    assert_eq!(bench.sound.read(0x04), 0x1256);
    assert_eq!(bench.word(RESULT), 0x12);
}

#[test]
fn writing_the_output_format_keeps_the_playing_volume() {
    let mut bench = Bench::new(&[(
        0,
        &[
            0xE3A0_0880, // MOV r0,#0x800000
            0xE280_0B0A, // ADD r0,r0,#0x2800
            0xE3A0_100F, // MOV r1,#15
            0xE5C0_1000, // STRB r1,[r0]
            0xE3A0_1000, // MOV r1,#0
            0xE5C0_1001, // STRB r1,[r0,#1]
            STOP,
        ],
    )]);
    // A looping PCM16 voice at full level, outside the ARM program.
    bench.set_word(RESULT, 0x2000_2000);
    for (offset, value) in [
        (0x04, 0x1000),
        (0x0C, 2), // Two PCM16 samples in the word.
        (0x10, 31),
        (0x14, 0x3FFF),
        (0x24, 0x0F00),
        (0x28, 0x20),
        (0x00, 0xC200),
        (ARM_RESET, 0),
    ] {
        bench.write(offset, value);
    }
    bench.run(4);
    assert_eq!(bench.sound.read(MASTER), 0, "write-only readback");
    assert_eq!(bench.sound.chip().common.master, 15);
    assert_eq!(
        bench.sound.sample([0; 2], &mut bench.memory[..]),
        [0x2000; 2]
    );
}

#[test]
fn the_dma_copies_both_ways_and_clears() {
    let mut bench = Bench::new(&[(0x1_2000, &[0xFFFF_1234, 0x0000_ABCD, 0x5555])]);
    let start = |bench: &mut Bench, memory: u16, register: u16, length: u16| {
        bench.write(DMA_MEMORY_HIGH, 1 << 9);
        bench.write(DMA_MEMORY_LOW, memory);
        bench.write(DMA_REGISTER, register);
        bench.write(DMA_LENGTH, length | 1);
    };
    start(&mut bench, 0x2000, 0x84, 8);
    let registers = |bench: &mut Bench| [0x84, 0x88, 0x8C].map(|at| bench.sound.read(at));
    assert_eq!(registers(&mut bench), [0x1234, 0xABCD, 0]);
    let done = Interrupt::DmaEnd.mask();
    assert_eq!(bench.sound.chip().common.main_pending & done, done);
    // The busy bit is clear again.
    assert_eq!(bench.sound.read(DMA_LENGTH) & 1, 0);
    start(&mut bench, 0x3000, 0x84, 0x8000 | 8);
    assert_eq!(
        (bench.word(0x1_3000), bench.word(0x1_3004)),
        (0x1234, 0xABCD)
    );
    start(&mut bench, 0x3000, 0x8000 | 0x84, 0x8000 | 4);
    assert_eq!((bench.word(0x1_3000), bench.word(0x1_3004)), (0, 0xABCD));
    start(&mut bench, 0x2000, 0x8000 | 0x84, 4);
    assert_eq!(registers(&mut bench), [0, 0xABCD, 0]);
}

#[test]
fn the_memory_can_be_closed_to_each_processor() {
    let mut bench = Bench::new(&[(0, &COUNT)]);
    // Closed to the main processor.
    bench.set_word(0x2000, 0x1111_1111);
    bench.write(DMA_MEMORY_HIGH, 1 << 3);
    bench.set_word(0x2000, 0x2222_2222);
    assert_eq!(bench.word(0x2000), 0);
    bench.write(DMA_MEMORY_HIGH, 0);
    assert_eq!(bench.word(0x2000), 0x1111_1111);
    // Closed to the sound processor, which then reads no program.
    bench.write(DMA_MEMORY_HIGH, 1 << 2);
    bench.write(ARM_RESET, 0);
    bench.run(2);
    assert_eq!(bench.word(RESULT), 0);
}

#[test]
fn the_fast_path_gives_the_same_sound_memory_and_state() {
    // A loop with a multiplication and a call that keeps registers on the
    // stack, and a handler that ends each interrupt.
    let main = [
        0xE3A0_DA02, // MOV sp,#0x2000
        0xE10F_0000, // MRS r0,CPSR
        0xE3C0_0040, // BIC r0,r0,#0x40
        0xE129_F000, // MSR CPSR,r0
        0xE3A0_6A01, // MOV r6,#0x1000
        0xE281_1001, // ADD r1,r1,#1
        0xE002_0191, // MUL r2,r1,r1
        0xE586_1000, // STR r1,[r6]
        0xE5C6_2006, // STRB r2,[r6,#6]
        0xEB00_0001, // BL to the routine
        0xE596_3000, // LDR r3,[r6]
        0xEAFF_FFF8, // B to the ADD
        0xE92D_4006, // STMDB sp!,{r1,r2,lr}
        0xE1B0_2122, // MOVS r2,r2,LSR #2
        0x1282_2003, // ADDNE r2,r2,#3
        0xE8BD_8006, // LDMIA sp!,{r1,r2,pc}
    ];
    let handler = [
        0xE288_8001, // ADD r8,r8,#1
        0xE3A0_9A01, // MOV r9,#0x1000
        0xE589_8010, // STR r8,[r9,#0x10]
        0xE3A0_A880, // MOV r10,#0x800000
        0xE28A_BB0A, // ADD r11,r10,#0x2800
        0xE3E0_C000, // MVN r12,#0
        0xE58B_C0A4, // STR r12,[r11,#0xA4]: nothing pending
        0xE3A0_C001, // MOV r12,#1
        0xE58B_C504, // STR r12,[r11,#0x504]: end of the interrupt
        0xE25E_F004, // SUBS pc,lr,#4
    ];
    let start = || {
        let mut bench = Bench::new(&[
            (0x00, &[0xEA00_0006]), // B 0x20
            (0x1C, &[0xEA00_0017]), // B 0x80
            (0x20, &main),
            (0x80, &handler),
        ]);
        bench.write(ARM_ENABLE, Interrupt::Sample.mask());
        bench.write(ARM_LEVEL, 0x80);
        bench
    };
    let (mut model, mut fast) = (start(), start());
    for turn in 0_u16..60 {
        // Held at first and once more in the middle.
        let held = u16::from(turn < 2 || turn == 30);
        // The main processor writes what the program reads.
        for bench in [&mut model, &mut fast] {
            bench.write(ARM_RESET, held);
            if turn % 7 == 0 {
                bench.set_word(RESULT, turn.into());
            }
        }
        let external = [turn.cast_signed() * 90, -7];
        let expected = model.sound.sample(external, &mut model.memory[..]);
        let output = fast.sound.sample_direct(external, &mut fast.memory[..]);
        assert_eq!(output, expected, "sample {turn}");
        assert_eq!(fast.sound, model.sound, "sample {turn}");
        assert!(fast.memory == model.memory, "sample {turn}");
    }
    assert!(model.word(RESULT + 0x10) > 20, "the handler ran");
    assert!(model.word(RESULT) > 20, "the program ran");
}
