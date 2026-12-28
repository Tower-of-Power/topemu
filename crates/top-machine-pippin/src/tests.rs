// SPDX-License-Identifier: MPL-2.0
//! The assembly, driven by small programs in the ROM socket.

use alloc::{boxed::Box, string::ToString, vec, vec::Vec};

use top_core::{Play, RunOutcome, System};
use top_pippin::{
    map::{IO_BASE, ROM_BASE, ROM_BYTES, Unit},
    model::Model,
};
use top_ppc::{Bus, Size};
use top_state::StateHash;
use top_time::{PippinTimebase, Time, civil::CivilTime};

use crate::{BuildError, Launch, Machine, Master, Pippin, Refusal, Stop};

/// First address of the exception vectors after a reset.
const VECTORS: u32 = 0xFFF0_0000;
pub const RESET: u32 = VECTORS + 0x100;
/// Configuration address of a register of the I/O controller.
const IO_CONFIGURATION: u32 = 5 << 11;

/// Instruction `op` with a register, a base register and a displacement.
const fn d(op: u32, rt: u32, ra: u32, value: u32) -> u32 {
    op << 26 | rt << 21 | ra << 16 | value & 0xFFFF
}

/// Instruction `op` of the group of opcode 31.
const fn x(op: u32, rt: u32, ra: u32, rb: u32) -> u32 {
    31 << 26 | rt << 21 | ra << 16 | rb << 11 | op << 1
}

/// `mtspr` or `mfspr`.
const fn special(op: u32, register: u32, number: u32) -> u32 {
    x(op, register, number & 31, number >> 5)
}

const fn mtspr(number: u32, register: u32) -> u32 {
    special(467, register, number)
}

pub const LOOP: u32 = 0x4800_0000;
const SC: u32 = 0x4400_0002;
const RFI: u32 = 0x4C00_0064;
const BLR: u32 = 0x4E80_0020;
const MFTB: u32 = special(371, 3, 268);
/// `lwarx r5, 0, r1` and `stwcx. r5, 0, r1`.
const LWARX: u32 = x(20, 5, 0, 1);
const STWCX: u32 = x(150, 5, 0, 1) | 1;
const DCBZ: u32 = x(1014, 0, 0, 1);
/// `mfcr r6`.
const MFCR: u32 = x(19, 6, 0, 0);

/// A ROM image under construction.
#[derive(Clone)]
pub struct Program {
    rom: Vec<u8>,
    at: usize,
}

impl Program {
    /// Starts at the reset vector.
    pub fn new() -> Self {
        let mut program = Self {
            rom: vec![0; ROM_BYTES],
            at: 0,
        };
        program.go(RESET);
        program
    }

    /// Continues at an address of the ROM.
    pub fn go(&mut self, address: u32) -> &mut Self {
        self.at = (address - ROM_BASE) as usize;
        self
    }

    pub fn word(&mut self, word: u32) -> &mut Self {
        self.rom[self.at..self.at + 4].copy_from_slice(&word.to_be_bytes());
        self.at += 4;
        self
    }

    pub fn words(&mut self, words: &[u32]) -> &mut Self {
        for word in words {
            self.word(*word);
        }
        self
    }

    /// `lis` and `ori`.
    pub fn set(&mut self, register: u32, value: u32) -> &mut Self {
        self.word(d(15, register, 0, value >> 16))
            .word(d(24, register, register, value))
    }

    /// Stores a big-endian word, through `r30` and `r31`.
    pub fn store(&mut self, address: u32, value: u32) -> &mut Self {
        self.set(30, address).set(31, value).word(d(36, 31, 30, 0))
    }

    /// Stores a little-endian word, through `r30` and `r31`.
    pub fn store_le(&mut self, address: u32, value: u32) -> &mut Self {
        self.set(30, address).set(31, value).word(x(662, 31, 0, 30))
    }

    /// Loads a little-endian word into `register`, through `r30`.
    pub fn load_le(&mut self, register: u32, address: u32) -> &mut Self {
        self.set(30, address).word(x(534, register, 0, 30))
    }

    /// Puts the I/O controller at its usual address.
    pub fn open_io(&mut self) -> &mut Self {
        self.store(0xF280_0000, IO_CONFIGURATION | 0x10)
            .store_le(0xF2C0_0000, IO_BASE)
            .store(0xF280_0000, IO_CONFIGURATION | 0x04)
            .store_le(0xF2C0_0000, 2)
    }

    /// Builds DMA commands in memory: operation, address and argument.
    pub fn commands(&mut self, at: u32, commands: &[[u32; 3]]) -> &mut Self {
        for (address, fields) in (at..).step_by(16).zip(commands) {
            for (address, field) in (address..).step_by(4).zip(fields) {
                self.store_le(address, *field);
            }
        }
        self
    }

    /// Gives the audio output channel its commands and opens its interrupt.
    pub fn channel(&mut self, commands: u32) -> &mut Self {
        self.store_le(IO_BASE + 0x880C, commands)
            .store_le(IO_BASE + 0x24, 1 << 8)
    }

    /// Sets the run bit of the audio output channel.
    pub fn start_channel(&mut self) -> &mut Self {
        self.store_le(IO_BASE + 0x8800, 0x8000_8000)
    }

    /// Takes `length` bytes at an address of the ROM from another image.
    pub fn with(mut self, other: &Self, address: u32, length: usize) -> Self {
        let at = (address - ROM_BASE) as usize;
        self.rom[at..at + length].copy_from_slice(&other.rom[at..at + length]);
        self
    }

    pub fn image(&self) -> Box<[u8]> {
        self.rom.clone().into()
    }

    pub fn launch(&self) -> Launch<'static> {
        Launch::new(Model::Atmark, self.image(), CivilTime::Y2000)
    }

    pub fn machine(&self) -> Machine {
        Machine::new(self.launch()).unwrap()
    }
}

/// Runs a system to a core clock.
pub fn run_to(system: &mut System<Pippin>, clock: u64) {
    let mut recovery = system.slot();
    let at = Time::pippin(clock * PippinTimebase::CORE_CLOCK);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
}

pub fn hash(system: &mut System<Pippin>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

/// A store of a word that requests an interrupt, then a stop.
pub const STORE_AND_STOP: [[u32; 3]; 2] = [[0x4030_0004, 0x3000, 0x1234_5678], [0x7000_0000, 0, 0]];

fn word_at(machine: &Machine, address: usize) -> u32 {
    let bytes = &machine.board().memory().ram().bytes()[address..address + 4];
    u32::from_be_bytes(bytes.try_into().unwrap())
}

/// Runs one whole instruction and returns its clocks.
fn instruction(machine: &mut Machine) -> u64 {
    let start = machine.clock();
    loop {
        machine.advance().unwrap();
        if machine.cpu().at_boundary() {
            return machine.clock() - start;
        }
    }
}

fn stop(machine: &mut Machine) -> crate::Refused {
    match machine.run(10_000) {
        Err(Stop::Refused(refused)) => refused,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_instruction_takes_the_latency_of_the_table() {
    let timed = [
        (d(14, 1, 0, 0x1000), 1),
        // divwu r2, r1, r1
        (x(459, 2, 1, 1), 37),
        (d(32, 3, 1, 0), 2),
        (d(36, 3, 1, 0), 2),
        // lmw and stmw of r28 to r31
        (d(46, 28, 1, 0), 2 + 4),
        (d(47, 28, 1, 0), 1 + 4),
        (DCBZ, 10),
        (LWARX, 2),
        (STWCX, 8),
        (MFTB, 1),
        (SC, 3),
    ];
    let mut program = Program::new();
    program.words(&timed.map(|(word, _)| word));
    let mut machine = program.machine();
    for (word, clocks) in timed {
        assert_eq!(instruction(&mut machine), clocks, "{word:#010x}");
    }
    assert_eq!(machine.cpu().reg.pc, VECTORS + 0xC00);
}

#[test]
fn the_time_base_steps_once_in_four_clocks() {
    // The divide moves the read off the grid of the time base.
    let mut program = Program::new();
    program.words(&[d(14, 1, 0, 1), x(459, 2, 1, 1), MFTB, LOOP]);
    let mut machine = program.machine();
    machine.run(39).unwrap();
    assert_eq!(machine.cpu().reg.gpr[3], 38 / 4);
    machine.run(100_000).unwrap();
    assert_eq!(machine.cpu().reg.tb, machine.clock() / 4);
    let tick = machine.now().edge / PippinTimebase::TIME_BASE_STEP;
    assert_eq!(machine.cpu().reg.tb, tick);
}

#[test]
fn the_decrementer_interrupts_when_it_passes_zero() {
    let mut program = Program::new();
    program
        .set(1, 0x8040)
        .words(&[d(14, 2, 0, 10), mtspr(22, 2), x(146, 1, 0, 0), LOOP]);
    program.go(VECTORS + 0x900).word(LOOP);
    let mut machine = program.machine();
    // The write is at clock 3, so the eleventh step after it is at 44.
    while machine.cpu().reg.pc < VECTORS + 0x900 {
        machine.advance().unwrap();
        assert!(machine.clock() < 100);
    }
    let taken = machine.clock();
    assert_eq!(taken, 44 + 3);
}

/// A program that waits for the interrupt of the store of
/// [`STORE_AND_STOP`], answers it and goes on.
pub fn with_channel_interrupt() -> Program {
    let mut program = Program::new();
    program
        .commands(0x2000, &STORE_AND_STOP)
        .open_io()
        .channel(0x2000)
        .set(1, 0x8040)
        .word(x(146, 1, 0, 0));
    let mut handler = program.clone();
    handler
        .go(VECTORS + 0x500)
        .load_le(5, IO_BASE + 0x20)
        .store_le(IO_BASE + 0x28, 1 << 8)
        .load_le(6, IO_BASE + 0x20)
        .word(RFI);
    handler.at = program.at;
    handler
}

#[test]
fn a_dma_command_stores_and_interrupts() {
    let mut program = with_channel_interrupt();
    program.start_channel().word(LOOP);
    let mut machine = program.machine();
    machine.run(1_000).unwrap();
    assert_eq!(word_at(&machine, 0x3000), 0x7856_3412);
    let gpr = machine.cpu().reg.gpr;
    assert_eq!((gpr[5], gpr[6]), (1 << 8, 0));
    // The handler has returned to the loop.
    assert!(machine.cpu().reg.pc < VECTORS + 0x500);
    assert_eq!(machine.board().memory().unanswered, 0);
}

#[test]
fn a_dma_store_ends_the_reservation() {
    for (dma, kept) in [(false, true), (true, false)] {
        let mut program = Program::new();
        program
            .commands(0x2000, &STORE_AND_STOP)
            .open_io()
            .channel(0x2000)
            .set(1, 0x3010)
            .set(30, IO_BASE + 0x8800)
            .set(31, if dma { 0x8000_8000 } else { 0 })
            .words(&[LWARX, x(662, 31, 0, 30), STWCX, MFCR, LOOP]);
        let mut machine = program.machine();
        machine.run(1_000).unwrap();
        assert_eq!(machine.cpu().reg.gpr[6] >> 29 & 1 == 1, kept);
    }
}

#[test]
fn registers_of_the_io_controller_have_byte_lanes() {
    let mut machine = Program::new().open_io().word(LOOP).machine();
    machine.run(200).unwrap();
    let board = &mut machine.board;
    board
        .write(IO_BASE + 0x24, Size::Word, 0x1234_5678)
        .unwrap();
    assert_eq!(board.interrupts().read(0x24), Some(0x7856_3412));
    for (at, size, value) in [
        (0x24, Size::Word, 0x1234_5678),
        (0x24, Size::Byte, 0x12),
        (0x26, Size::Half, 0x5678),
    ] {
        let read = board.read(IO_BASE + at, size, top_ppc::Access::Read);
        assert_eq!(read, Ok(value));
    }
    assert_eq!(board.refusal, None);
}

#[test]
fn a_unit_that_is_not_modelled_stops_the_run_with_its_name() {
    let cases = [
        (0xF200_0000, Unit::PciIo),
        (0xF2E0_0000, Unit::PciSpecial),
        (IO_BASE + 0x1_0000, Unit::Scsi),
        (IO_BASE + 0x1_3000, Unit::Serial),
        (IO_BASE + 0x1_4050, Unit::Audio),
        (IO_BASE + 0x1_6000, Unit::Via),
        (IO_BASE + 0x1_8030, Unit::ScsiFast),
        (IO_BASE + 0x1_D000, Unit::ChipSelect(4)),
        // Registers of a modelled unit that no source describes.
        (0xF080_0028, Unit::Video),
        (IO_BASE + 0x38, Unit::IoController),
        (IO_BASE + 0x8B00, Unit::IoController),
    ];
    for (address, unit) in cases {
        for (write, op) in [(false, 32), (true, 36)] {
            let mut program = Program::new();
            program
                .open_io()
                .set(1, address)
                .words(&[d(op, 2, 1, 0), LOOP]);
            let mut machine = program.machine();
            let refused = stop(&mut machine);
            let expected = Refusal::Access {
                unit,
                address,
                size: Size::Word,
                write,
                master: Master::Processor,
            };
            assert_eq!(refused.refusal, expected);
            assert_eq!(refused.clock, machine.clock());
            assert_eq!(machine.refused(), Some(refused));
            // It stays stopped, and a second run stops at the same clock.
            assert_eq!(machine.advance(), Err(Stop::Refused(refused)));
            assert_eq!(stop(&mut program.machine()), refused);
        }
    }
}

#[test]
fn the_error_says_what_and_where() {
    let mut program = Program::new();
    program.set(1, 0xF200_0004).word(d(38, 2, 1, 0));
    let text = stop(&mut program.machine()).to_string();
    assert_eq!(
        text,
        "Pippin expansion bus I/O space is not modelled: 1-byte write at \
         0xf2000004, program at 0xfff00108"
    );

    // A channel that stores to a device.
    let mut program = Program::new();
    program
        .commands(0x2000, &[[0x4000_0004, 0xF100_0000, 0]])
        .open_io()
        .channel(0x2000)
        .start_channel()
        .word(LOOP);
    let refused = stop(&mut program.machine());
    let Refusal::Access { unit, master, .. } = refused.refusal else {
        panic!("{refused}");
    };
    assert_eq!((unit, master), (Unit::ColourTable, Master::Channel(8)));
    let text = refused.to_string();
    assert!(text.starts_with("Pippin video controller does not answer DMA"));
    assert!(text.contains(" by DMA channel 8, "));

    // A narrow store to the I/O controller.
    let mut program = Program::new();
    program
        .open_io()
        .set(1, IO_BASE + 0x24)
        .word(d(38, 2, 1, 0));
    let refused = stop(&mut program.machine());
    assert!(matches!(
        refused.refusal,
        Refusal::Access {
            size: Size::Byte,
            write: true,
            ..
        }
    ));

    // `eciwx`, with external control enabled.
    let eciwx = x(310, 2, 0, 1);
    let mut program = Program::new();
    program.set(1, 0x8000_0000).words(&[mtspr(282, 1), eciwx]);
    let refused = stop(&mut program.machine());
    assert_eq!(refused.refusal, Refusal::Instruction(eciwx));
}

#[test]
fn a_checkstop_holds_the_processor_until_a_reset() {
    let mut program = Program::new();
    program.set(1, 0x8000_0000).words(&[mtspr(8, 1), BLR]);
    let mut machine = program.machine();
    machine.run(100).unwrap();
    assert!(machine.is_halted());
    let (pc, tb) = (machine.cpu().reg.pc, machine.cpu().reg.tb);
    machine.run(100).unwrap();
    assert_eq!((machine.cpu().reg.pc, machine.cpu().reg.tb), (pc, tb));
    assert!(machine.clock() >= 200);
    machine.reset();
    assert_eq!(machine.cpu().reg.pc, RESET);
    machine.advance().unwrap();
    assert!(!machine.is_halted());
    assert!(machine.clock() >= 200);
}

#[test]
fn a_reset_keeps_the_memory() {
    let mut program = with_channel_interrupt();
    program.start_channel().word(LOOP);
    let mut machine = program.machine();
    machine.run(1_000).unwrap();
    machine.reset();
    assert_eq!(word_at(&machine, 0x3000), 0x7856_3412);
    assert_eq!(machine.board().memory().bridge.io_base(), None);
    assert_eq!(machine.board().interrupts().read(0x24), Some(0));
    assert_eq!(machine.board().channels()[8].read(0x0C), Some(0));
}

#[test]
fn the_machine_stops_at_the_horizon() {
    let mut machine = Program::new().word(LOOP).machine();
    let last = PippinTimebase::HORIZON.div_ceil(PippinTimebase::CORE_CLOCK);
    machine.clock = last - 3;
    let now = machine.now().edge;
    machine.board.desktop.skip_to(now);
    machine.board.sound.skip_to(now);
    assert_eq!(machine.run(100), Err(Stop::Horizon));
    assert_eq!(machine.clock(), last);
    assert_eq!(machine.cpu().reg.pc, RESET);
    assert_eq!(machine.advance(), Err(Stop::Horizon));
    assert_eq!(machine.clock(), last);
}

#[test]
fn all_models_build_with_stock_and_expanded_ram_and_refuse_invalid_sizes() {
    let new = |model, module_mib, rom: Box<[u8]>| {
        Machine::new(Launch {
            module_mib,
            ..Launch::new(model, rom, CivilTime::Y2000)
        })
    };
    let rom = || Program::new().image();
    for (model, stock_ram_mib) in [(Model::Atmark, 5), (Model::AtWorld, 5), (Model::Kmp2000, 7)] {
        let stock = Machine::new(Launch::new(model, rom(), CivilTime::Y2000)).unwrap();
        assert_eq!(stock.model(), model);
        assert_eq!(
            stock.board().memory().ram().bytes().len(),
            stock_ram_mib << 20
        );
        for (module, ram_mib) in [(0, 5), (2, 7), (4, 9), (8, 13), (16, 21)] {
            let machine = new(model, module, rom()).unwrap();
            assert_eq!(machine.model(), model);
            assert_eq!(machine.board().memory().ram().bytes().len(), ram_mib << 20);
        }
        for bad in [1, 3, 32] {
            let expected = BuildError::Memory {
                model,
                module_mib: bad,
            };
            assert_eq!(new(model, bad, rom()).err(), Some(expected));
        }
    }
    let short = new(Model::Atmark, 0, vec![0; 4].into()).err();
    assert_eq!(short, Some(BuildError::RomSize));
}
