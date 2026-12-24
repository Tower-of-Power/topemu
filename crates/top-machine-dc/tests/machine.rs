// SPDX-License-Identifier: MPL-2.0
//! Small programs in the place of the boot ROM. Expected times come from the
//! table of ADR-0060 §2 and the durations in `schedule`.
use top_dc::{Broadcast, Cable, ConsoleProfile, ConsoleRegion};
use top_holly::sb::normal;
use top_machine_dc::{BuildError, Halt, Machine, Setup};
use top_maple::{ControllerCondition, DeviceInfo};
use top_time::civil::CivilTime;
use top_time::{DcTimebase, Time};

const CORE: u64 = DcTimebase::CORE_CLOCK;
const SECOND: u64 = DcTimebase::TICKS_PER_SECOND;
/// Offset of the constants in the program.
const POOL: usize = 0x300;
const RAM: u32 = 0xAC00_0000;
const NORMAL: u32 = 0xA05F_6900;
/// Mask of the normal interrupts at level 6.
const MASK_6: u32 = 0xA05F_6930;
const MAPLE: u32 = 0xA05F_6C00;
const CORE_REGS: u32 = 0xA05F_8000;
const SLEEP: u16 = 0x001B;
const NOP: u16 = 0x0009;

/// Puts instructions and constants in a boot ROM.
struct Program {
    rom: Vec<u8>,
    at: usize,
    constants: usize,
}

impl Program {
    fn new() -> Self {
        Self {
            rom: vec![0; 0x20_0000],
            at: 0,
            constants: 0,
        }
    }

    fn code(&mut self, words: &[u16]) -> &mut Self {
        for word in words {
            self.rom[self.at..self.at + 2].copy_from_slice(&word.to_le_bytes());
            self.at += 2;
        }
        self
    }

    /// `register` = `value`, one instruction.
    fn set(&mut self, register: u16, value: u32) -> &mut Self {
        let place = POOL + 4 * self.constants;
        self.constants += 1;
        self.rom[place..place + 4].copy_from_slice(&value.to_le_bytes());
        let distance = (place - ((self.at & !3) + 4)) / 4;
        self.code(&[0xD000 | register << 8 | u16::try_from(distance).unwrap()])
    }

    /// Stores longwords, with r0 and r1.
    fn store(&mut self, writes: &[(u32, u32)]) -> &mut Self {
        for &(address, value) in writes {
            self.set(0, value).set(1, address).code(&[0x2102]);
        }
        self
    }

    /// Stores halfwords, with r0 and r1.
    fn store16(&mut self, writes: &[(u32, u32)]) -> &mut Self {
        for &(address, value) in writes {
            self.set(0, value).set(1, address).code(&[0x2101]);
        }
        self
    }

    /// Lets interrupts in, with the vectors at `base`.
    fn listen(&mut self, base: u32) -> &mut Self {
        self.set(0, base)
            .code(&[0x402E])
            .set(0, 0x4000_0000)
            .code(&[0x400E])
    }

    /// Sleeps for ever.
    fn halt(&mut self) -> &mut Self {
        // sleep; bra -2; nop
        self.code(&[SLEEP, 0xAFFD, NOP])
    }

    fn machine(&self) -> Machine {
        self.with(ConsoleProfile::retail(ConsoleRegion::Japan))
    }

    fn with(&self, profile: ConsoleProfile) -> Machine {
        Machine::new(Setup {
            profile,
            boot: self.rom.clone().into(),
            flash: None,
            date: CivilTime::new(1_000_000_000).unwrap(),
        })
        .unwrap()
    }
}

fn run(machine: &mut Machine, target: u64) {
    machine.run_until(Time::dc(target)).unwrap();
}

/// The longword at an offset of main memory.
fn word(machine: &Machine, offset: usize) -> u32 {
    let bytes = &machine.main_memory()[offset..offset + 4];
    u32::from_le_bytes(bytes.try_into().unwrap())
}

fn raised(machine: &Machine, bit: u32) -> bool {
    machine.board().irq.read(0x100).unwrap() & (1 << bit) != 0
}

/// The offsets of the program that counts vertical blanks.
const COUNT: usize = 0x1000;
const TIMES: usize = 0x2000;

/// Counts the starts of vertical blanking at `COUNT` and notes a timer at
/// each of them from `TIMES` on. `video` sets the picture up.
fn blank_counter(video: &[(u32, u32)]) -> Program {
    let mut program = Program::new();
    program.store(video);
    // Timer 0 counts down from the top, every fourth module clock.
    program.store(&[(0xFFD8_000C, u32::MAX)]);
    program.set(0, 1).set(1, 0xFFD8_0004).code(&[0x2100]);
    program.store(&[(MASK_6, 1 << normal::VBLANK_IN)]);
    program.set(8, RAM + 0x2000).set(9, RAM + 0x1000);
    program.listen(0xA000_0000 - 0x600 + 0x200).halt();
    // The handler, at VBR + 600.
    program.at = 0x200;
    program
        .set(1, 0xFFD8_000C)
        .code(&[0x6212, 0x2822, 0x7804]) // Note the timer.
        .code(&[0x6292, 0x7201, 0x2922]) // Count.
        .set(0, 1 << normal::VBLANK_IN)
        .set(1, NORMAL)
        .code(&[0x2102, 0x6212]) // Clear the interrupt and read it back.
        .code(&[0x002B, NOP]);
    program
}

const VIDEO_REGISTERS: [u32; 3] = [
    CORE_REGS + 0x0D8, // SPG_LOAD
    CORE_REGS + 0x0D0, // SPG_CONTROL
    CORE_REGS + 0x044, // FB_R_CTRL
];

#[test]
fn vertical_blanking_and_the_timer_keep_the_ratio_of_the_clocks() {
    // Load, control, pixel clock; ticks of a frame and fields in it.
    let vga = [0x020C_0359, 0x100, 1 << 23];
    let ntsc = [0x020C_0359, 0x150, 0];
    let pal = [0x0270_035F, 0x190, 0];
    for (values, frame, fields) in [
        (vga, 6_709_903_200, 1),
        (ntsc, 13_419_806_400, 2),
        (pal, 16_087_680_000, 2),
    ] {
        let video: Vec<_> = VIDEO_REGISTERS.into_iter().zip(values).collect();
        let mut machine = blank_counter(&video).machine();
        let frames = 4;
        run(&mut machine, frames * frame + 10 * 14_896 * 2 * 864);
        let count = word(&machine, COUNT);
        assert_eq!(u64::from(count), frames * fields, "{values:X?}");
        // From a field to the same field of the next frame.
        let fields = usize::try_from(fields).unwrap();
        let time = |n: usize| word(&machine, TIMES + 4 * n);
        let expected = frame / (4 * DcTimebase::MODULE_CLOCK);
        for n in 0..3 * fields {
            let passed = time(n).wrapping_sub(time(n + fields));
            assert!(
                u64::from(passed).abs_diff(expected) <= 1,
                "{passed} instead of {expected}"
            );
        }
    }
}

#[test]
fn a_second_has_44100_samples() {
    let mut machine = Program::new().halt().machine();
    // A sample ends at the tick of the cut, so it comes after it.
    run(&mut machine, SECOND);
    assert_eq!(machine.take_audio().len(), 44_099);
    run(&mut machine, SECOND + CORE);
    assert_eq!(machine.take_audio().len(), 1);
    assert_eq!(machine.now(), Time::dc(SECOND + CORE));
    let clock = &machine.board().clock;
    assert_eq!(clock.date(), CivilTime::new(1_000_000_001));
}

/// The time of a loop: one clock for DT, two for a taken BF.
#[test]
fn a_loop_takes_the_clocks_of_the_manual() {
    let mut program = Program::new();
    program.set(3, 1000).code(&[0x4310, 0x8BFD]); // dt r3; bf -1
    program.store(&[(RAM, 1)]).halt();
    let mut machine = program.machine();
    let mut clocks = 0;
    while word(&machine, 0) == 0 {
        clocks += 1;
        run(&mut machine, clocks * CORE);
    }
    // Three loads and one store around the loop, whose last BF is not taken.
    assert_eq!(clocks, 1 + 999 * 3 + 2 + 2 + 2);
}

/// Everything of a machine that a program could see, without the memories
/// that the programs here do not use.
fn view(machine: &Machine) -> (String, Vec<u8>) {
    let board = machine.board();
    let chips = format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        machine.processor(),
        board.irq,
        board.spg,
        board.render,
        board.maple,
        board.ta_dma,
        board.sound,
    );
    (chips, machine.main_memory()[..0x4000].to_vec())
}

#[test]
fn a_cut_at_every_clock_changes_nothing() {
    let mut program = Program::new();
    program.store(&[
        (0xFFD8_000C, 50), // Timer 0: 50 counts, then its interrupt.
        (0xFFD8_0008, 40),
    ]);
    program.store16(&[(0xFFD8_0010, 0x20), (0xFFD0_0004, 0xF000)]);
    program.set(0, 1).set(1, 0xFFD8_0004).code(&[0x2100]);
    program.listen(0xA000_0000 - 0x600 + 0x200);
    program.set(5, RAM + 0x100).set(6, 0xFFD8_000C);
    program.code(&[
        0x451B, // tas.b @r5
        0x6262, // mov.l @r6,r2
        0xAFFC, // bra to the start
        0x2522, // mov.l r2,@r5 in its slot
    ]);
    program.at = 0x200;
    program.set(1, 0xFFD8_0010).set(0, 0x20).code(&[
        0x6411, // Read the flag, then clear it.
        0x2101, 0x7A01, // add #1,r10
        0x002B, NOP,
    ]);
    let end = 6_000 * CORE;
    let mut whole = program.machine();
    run(&mut whole, end);
    let mut cut = program.machine();
    for clock in 1..=6_000 {
        run(&mut cut, clock * CORE);
    }
    assert!(whole.processor().cpu.regs.r[10] > 5, "no interrupts");
    assert_eq!(view(&whole), view(&cut));
    assert_eq!(whole.now(), cut.now());
    // A cut between two core clocks is the next one.
    let mut odd = program.machine();
    run(&mut odd, end - 1);
    assert_eq!(view(&whole), view(&odd));
}

/// Asks the ports 0 and 1 for their status, then sleeps.
fn maple_request() -> Program {
    let request = |port: u32| 0x0000_0001 | (0x20 | port << 6) << 8 | (port << 6) << 16;
    let mut program = Program::new();
    program
        .store(&[
            (RAM + 0x100, 0),
            (RAM + 0x104, 0x0C00_0200),
            (RAM + 0x108, request(0)),
            (RAM + 0x10C, 0x8001_0000),
            (RAM + 0x110, 0x0C00_0300),
            (RAM + 0x114, request(1)),
            (MAPLE + 0x8C, 0x6155_007F),
            (MAPLE + 0x04, 0x0C00_0100),
            (MAPLE + 0x14, 1),
            (MAPLE + 0x18, 1),
        ])
        .halt();
    program
}

#[test]
fn a_controller_answers_and_an_empty_port_times_out() {
    let mut machine = maple_request().machine();
    machine.set_controller(0, Some(ControllerCondition::idle()));
    let microsecond = SECOND / 1_000_000;
    // The request has 40 bits and the reply 29 words and 8 bits, at 2 Mbit/s.
    // The empty port is given up 300 microseconds after its request began.
    let reply_bits = 29 * 32 + 8;
    let end = 20 + reply_bits / 2 + 300;
    run(&mut machine, end * microsecond);
    assert_eq!(word(&machine, 0x200), 0x1C20_0005);
    let info: DeviceInfo = top_maple::Device::info(&top_maple::Controller::default());
    for (n, expected) in info.to_words().into_iter().enumerate() {
        assert_eq!(word(&machine, 0x204 + 4 * n), expected, "word {n}");
    }
    assert_eq!(word(&machine, 0x300), 0);
    assert!(!raised(&machine, normal::MAPLE_DMA_DONE));
    // A few microseconds for the program that starts the transfer.
    run(&mut machine, (end + 5) * microsecond);
    assert_eq!(word(&machine, 0x300), u32::MAX);
    assert!(raised(&machine, normal::MAPLE_DMA_DONE));
}

#[test]
fn the_processor_feeds_the_tile_accelerator_by_dma() {
    let mut program = Program::new();
    program.set(2, RAM + 0x1000).set(3, 0x100).set(4, 0);
    // mov.l r4,@r2; add #4,r2; add #1,r4; dt r3; bf to the start
    program.code(&[0x2242, 0x7204, 0x7401, 0x4310, 0x8BFA]);
    program.store(&[
        (0xFFA0_0020, 0x0C00_1000), // SAR2
        (0xFFA0_0028, 0x20),        // DMATCR2
        (0xFFA0_002C, 0x12C1),      // CHCR2
        (0xFFA0_0040, 0x8201),      // DMAOR
        (0xA05F_6800, 0x1100_0000), // Straight into the texture memory.
        (0xA05F_6804, 0x400),
        (0xA05F_6808, 1),
    ]);
    program.halt();
    let mut machine = program.machine();
    run(&mut machine, SECOND / 1_000);
    assert!(raised(&machine, normal::CH2_DMA_DONE));
    let texture = &machine.texture_memory()[..0x400];
    for (n, bytes) in (0u32..).zip(texture.chunks(4)) {
        assert_eq!(bytes, n.to_le_bytes(), "word {n}");
    }
}

#[test]
fn a_render_ends_after_its_pixels() {
    let mut program = Program::new();
    program.store(&[
        // One entry of the region array, the last, with empty lists.
        (0xA500_0000, 0x8000_0000),
        (0xA500_0004, 0x8000_0000),
        (0xA500_0008, 0x8000_0000),
        (0xA500_000C, 0x8000_0000),
        (0xA500_0010, 0x8000_0000),
        (0xA500_0014, 0x8000_0000),
        (CORE_REGS + 0x008, 0), // End the reset of the renderer.
        (CORE_REGS + 0x02C, 0),
        (CORE_REGS + 0x060, 0x0010_0000),
        (CORE_REGS + 0x014, 1),
        (RAM, 1),
    ]);
    program.halt();
    let mut machine = program.machine();
    let mut clocks = 0;
    while word(&machine, 0) == 0 {
        clocks += 1;
        run(&mut machine, clocks * CORE);
    }
    let bits = [
        normal::RENDER_DONE_ISP,
        normal::RENDER_DONE_TSP,
        normal::RENDER_DONE_VIDEO,
    ];
    let start = clocks * CORE;
    run(&mut machine, start + 1_010 * DcTimebase::BUS_CLOCK);
    assert!(bits.iter().all(|&bit| !raised(&machine, bit)));
    run(&mut machine, start + 1_025 * DcTimebase::BUS_CLOCK);
    assert!(bits.iter().all(|&bit| raised(&machine, bit)));
}

#[test]
fn a_program_resets_the_console() {
    let mut program = Program::new();
    program.set(1, RAM).code(&[0x6212, 0x7201, 0x2122]); // Count the starts.
    program.set(3, 1000).code(&[0x4310, 0x8BFD]);
    program.store(&[(MASK_6, 0xFF), (0xA05F_6890, 0x7611)]);
    program.halt();
    let mut machine = program.machine();
    run(&mut machine, 10_000 * CORE);
    assert_eq!(word(&machine, 0), 4);
}

#[test]
fn the_cable_and_the_standard_are_on_the_port() {
    let mut program = Program::new();
    program.set(1, 0xFF80_0030).code(&[0x6212]); // PDTRA
    program.set(1, RAM).code(&[0x2122]).halt();
    let mut machine = program.with(ConsoleProfile {
        cable: Cable::Rgb,
        broadcast: Broadcast::Pal,
        ..ConsoleProfile::default()
    });
    run(&mut machine, 100 * CORE);
    assert_eq!(word(&machine, 0) & 0x31C, 0x204);
}

#[test]
fn a_launch_needs_whole_roms_and_time_has_an_end() {
    let setup = |boot: usize, flash: usize| {
        let machine = Machine::new(Setup {
            profile: ConsoleProfile::default(),
            boot: vec![0; boot].into(),
            flash: Some(vec![0; flash].into()),
            date: CivilTime::new(0).unwrap(),
        });
        machine.map(|_| ())
    };
    assert_eq!(setup(0x20_0000, 0x2_0000), Ok(()));
    assert_eq!(
        setup(0x10_0000, 0x2_0000),
        Err(BuildError::BootSize(0x10_0000))
    );
    assert_eq!(
        setup(0x20_0000, 0x4_0000),
        Err(BuildError::FlashSize(0x4_0000))
    );
    let mut machine = Program::new().halt().machine();
    let end = Time::dc(DcTimebase::HORIZON);
    assert_eq!(machine.run_until(end), Err(Halt::Horizon));
    assert_eq!(machine.now(), Time::dc(0));
}
