// SPDX-License-Identifier: MPL-2.0
//! Programs for the tests. They run from the memory of the signal processor,
//! where a console puts the boot code.

use alloc::{vec, vec::Vec};

use top_n64::cic::{BOOT_CODE_BYTES, BOOT_CODE_OFFSET};
use top_n64::vi::NTSC;

use crate::{Boot, Cic, Launch, Machine, SaveKind, Standard};

/// Bytes of the cartridge.
pub(crate) const CARTRIDGE: usize = 0x4000;
/// Main memory that the busy program uses.
pub(crate) const FRAME_BUFFER: u32 = 0x10_0000;
pub(crate) const COPY: u32 = 0x2000;
pub(crate) const COMMANDS: u32 = 0x3000;
pub(crate) const SENT: u32 = 0x4000;
pub(crate) const ANSWER: u32 = 0x4040;
pub(crate) const SOUND: u32 = 0x5000;
/// Data memory that the program of the signal processor counts in. It is
/// below the boot code.
pub(crate) const COUNTER: usize = 0;
/// Colour of the rectangle.
pub(crate) const ORANGE: u32 = 0xff80_00ff;

/// Main memory without the cache.
const KSEG1: u32 = 0xa000_0000;
const T0: u32 = 8;
const T1: u32 = 9;

/// A program in machine code.
#[derive(Default)]
pub(crate) struct Program(Vec<u32>);

impl Program {
    fn load(&mut self, register: u32, value: u32) {
        self.0.push(0x3c00_0000 | register << 16 | value >> 16);
        self.0
            .push(0x3400_0000 | register << 21 | register << 16 | value & 0xffff);
    }

    /// Stores a word at a physical address.
    pub(crate) fn store(&mut self, address: u32, value: u32) {
        self.load(T0, value);
        self.load(T1, KSEG1 | address);
        // SW t0, 0(t1)
        self.0.push(0xad28_0000);
    }

    /// Reads a word from a physical address into t0.
    pub(crate) fn read(&mut self, address: u32) {
        self.load(T1, KSEG1 | address);
        // LW t0, 0(t1)
        self.0.push(0x8d28_0000);
    }

    /// Waits until the bits of a word are clear.
    pub(crate) fn wait(&mut self, address: u32, mask: u32) {
        assert!(mask <= 0xffff);
        self.read(address);
        // ANDI t0, t0, mask; BNE t0, r0, to the load; NOP
        self.0.extend([0x3108_0000 | mask, 0x1500_fffd, 0]);
    }

    /// Appends raw big-endian instruction words.
    pub(crate) fn raw(&mut self, words: &[u32]) {
        self.0.extend_from_slice(words);
    }

    /// Divides for ever, which takes few parts for much time.
    pub(crate) fn idle(&mut self) {
        // DDIV r0, t1; BEQ r0, r0, to the division; NOP
        self.0.extend([0x0009_001e, 0x1000_fffe, 0]);
    }

    /// Waits for ever in a branch to itself in cached memory. The timer
    /// interrupts it every 502 clocks or so.
    pub(crate) fn wait_for_the_timer(&mut self) {
        // The handler: MFC0 k0, Compare; ADDIU k0, k0, 251; MTC0 k0, Compare;
        // ERET. The loop: BEQ r0, r0, to itself; NOP.
        let handler = [0x401a_5800, 0x275a_00fb, 0x409a_5800, 0x4200_0018];
        for (address, word) in (0x180..).step_by(4).zip(handler) {
            self.store(address, word);
        }
        self.store(0x1000, 0x1000_ffff);
        self.store(0x1004, 0);
        // MFC0 t0, Config; ORI t0, t0, 3; MTC0 t0, Config
        self.0.extend([0x4008_8000, 0x3508_0003, 0x4088_8000]);
        // MFC0 t0, Count; ADDIU t0, t0, 251; MTC0 t0, Compare
        self.0.extend([0x4008_4800, 0x2508_00fb, 0x4088_5800]);
        self.load(T1, 0x8000_1000);
        self.load(T0, 0x8001);
        // MTC0 t0, Status; JR t1; NOP
        self.0.extend([0x4088_6000, 0x0120_0008, 0]);
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.0.iter().flat_map(|word| word.to_be_bytes()).collect()
    }

    /// The cartridge with this boot code, and bytes to copy after it.
    pub(crate) fn cartridge(&self) -> Vec<u8> {
        let code = self.bytes();
        assert!(code.len() <= BOOT_CODE_BYTES);
        let mut image = vec![0; CARTRIDGE];
        image[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        image[BOOT_CODE_OFFSET..][..code.len()].copy_from_slice(&code);
        for (at, byte) in image[0x1000..].iter_mut().enumerate() {
            *byte = ((at * 7) >> 2).to_le_bytes()[0];
        }
        image
    }

    pub(crate) fn launch(&self) -> Launch {
        Launch {
            standard: Standard::Ntsc,
            expansion_pak: false,
            boot: Boot::Direct,
            cartridge: self.cartridge().into(),
            chip: Some(Cic::Nus6102),
            save: SaveKind::Eeprom4k,
            clock: false,
            clock_start: top_time::civil::CivilTime::Y2000,
            clock_away: None,
        }
    }

    /// A console with main memory ready, as the boot code leaves it.
    pub(crate) fn machine(&self) -> Machine {
        let mut machine = Machine::new(self.launch()).unwrap();
        machine.board.ram.boot();
        machine
    }
}

/// Turns the picture on: 320 by 240 dots of 32 bits.
pub(crate) fn video(program: &mut Program) {
    let base = 0x0440_0000;
    for (register, value) in [
        (1, FRAME_BUFFER),
        (2, 320),
        (3, 0x100),
        (5, NTSC.burst),
        (6, NTSC.v_total_progressive),
        (7, NTSC.h_total),
        (8, NTSC.h_total << 16 | NTSC.h_total),
        (9, NTSC.h_start << 16 | NTSC.h_end),
        (10, NTSC.v_start << 16 | NTSC.v_end),
        (12, 0x200),
        (13, 0x400),
        (0, 0x303),
    ] {
        program.store(base + 4 * register, value);
    }
}

/// Keeps every unit busy.
pub(crate) fn busy() -> Program {
    // The signal processor: ADDIU r1, r1, 1; SW r1, 0(r0); J 0; NOP
    busy_with_signal(&[0x2421_0001, 0xac01_0000, 0x0800_0000, 0])
}

/// Same work on the rest of the board with a different RSP program.
pub(crate) fn busy_with_signal(instructions: &[u32]) -> Program {
    let mut program = Program::default();
    for (offset, &word) in (0..).step_by(4).zip(instructions) {
        program.store(0x0400_1000 + offset, word);
    }
    program.store(0x0408_0000, 0);
    program.store(0x0404_0010, 1);
    // A transfer of its data memory to main memory.
    program.store(0x0404_0000, 0x800);
    program.store(0x0404_0004, 0x6000);
    program.store(0x0404_000c, 0x3ff);

    // Sound: 16 samples, played twice.
    for offset in (0..0x40).step_by(4) {
        program.store(SOUND + offset, 0x4000_c000);
    }
    program.store(0x0450_0010, 1103);
    program.store(0x0450_0014, 15);
    program.store(0x0450_0008, 1);
    for _ in 0..2 {
        program.store(0x0450_0000, SOUND);
        program.store(0x0450_0004, 0x40);
    }

    // The cartridge, to main memory.
    program.store(0x0460_0000, COPY);
    program.store(0x0460_0004, 0x1000_1000);
    program.store(0x0460_000c, 0x7ff);

    // A rectangle in fill mode: scissor, image, mode, colour, rectangle, end.
    let list = [
        0x2d00_0000,
        320 << 14 | 240 << 2,
        0x3f18_0000 | 0x13f,
        FRAME_BUFFER,
        0x2f30_0000,
        0,
        0x3700_0000,
        ORANGE,
        0x3600_0000 | 319 << 14 | 239 << 2,
        0,
        0x2900_0000,
        0,
    ];
    for (offset, word) in (0..).step_by(4).zip(list) {
        program.store(COMMANDS + offset, word);
    }
    program.store(0x0410_0000, COMMANDS);
    program.store(0x0410_0004, COMMANDS + 4 * 12);

    video(&mut program);

    // A joybus frame: the state of the first controller.
    program.store(SENT, 0xff01_0401);
    program.store(SENT + 4, 0xffff_ffff);
    program.store(SENT + 8, 0xfe00_0000);
    program.store(SENT + 0x3c, 1);
    program.store(0x0480_0000, SENT);
    program.store(0x0480_0010, 0x1fc0_07c0);
    program.wait(0x0480_0018, 3);
    program.store(0x0480_0000, ANSWER);
    program.store(0x0480_0004, 0x1fc0_07c0);
    program.idle();
    program
}
