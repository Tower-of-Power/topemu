// SPDX-License-Identifier: MPL-2.0
//! The step loop with programs written for these tests, in the socket of the
//! boot ROM.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use top_saturn::bus::{Access, Width};
use top_saturn::map::BOOT_ROM_BYTES;
use top_saturn::profile::Profile;
use top_smpc::rtc::Start;
use top_smpc::{Area, Command};
use top_state::{Pod, Put, StateError, Stateful};
use top_time::civil::CivilTime;
use top_time::{SaturnClock, Time};

use crate::machine::{BootRomSize, Horizon, Machine};
use crate::processor::{LocalTime, reached};
use crate::state::Scalars;

const ENTRY: u32 = 0x400;
/// The words that the program counts in, from the start of the work RAM.
const STARTED: u32 = 0x00;
const MASTER_LOOPS: u32 = 0x10;
const SLAVE_LOOPS: u32 = 0x14;
const MASTER_BLANKS: u32 = 0x20;
const SLAVE_BLANKS: u32 = 0x24;
const SLAVE_LINES: u32 = 0x28;
const NMIS: u32 = 0x2C;
const UNCACHED_RAM: u32 = 0x2600_0000;
/// The SCU mask that lets only V-blank-in through.
const V_BLANK_ONLY: u32 = 0xBFFE;

const NOP: u16 = 0x0009;

pub(super) const START: Start = Start {
    now: CivilTime::Y2000,
    away: None,
    kept: None,
};

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// The saved form without the envelope of the kernel.
impl Machine {
    fn save(&self) -> Vec<u8> {
        let mut out = Bytes(Vec::new());
        self.scalars().put(&mut out);
        self.blocks(|memory| out.put(memory.bytes()));
        out.0
    }

    fn load(&mut self, saved: &[u8]) -> Result<(), StateError> {
        let mut rest = saved;
        let mut scalars = Box::new(self.scalars());
        Pod::get(&mut *scalars, &mut rest)?;
        Self::validate(&scalars, &self.params)?;
        let mut length = 0;
        self.blocks(|memory| length += memory.len());
        if rest.len() != length {
            return Err(StateError::Layout);
        }
        self.blocks_mut(|memory| {
            let (bytes, later) = rest.split_at(memory.len());
            assert!(memory.write(0, bytes));
            rest = later;
        });
        self.load_scalars(&scalars);
        Ok(())
    }
}

/// Just enough of an assembler.
pub(super) struct Assembly {
    base: u32,
    words: Vec<u16>,
    literals: Vec<(usize, u32)>,
}

impl Assembly {
    fn at(base: u32) -> Self {
        Self {
            base,
            words: Vec::new(),
            literals: Vec::new(),
        }
    }

    fn op(&mut self, word: u16) -> &mut Self {
        self.words.push(word);
        self
    }

    /// `mov.l value, Rn`
    fn load(&mut self, n: u16, value: u32) -> &mut Self {
        self.literals.push((self.words.len(), value));
        self.op(0xD000 | n << 8)
    }

    /// `mov.l Rm, @Rn`
    fn store(&mut self, m: u16, n: u16) -> &mut Self {
        self.op(0x2002 | n << 8 | m << 4)
    }

    /// Write a constant to a long word, through R4 and R5.
    fn poke(&mut self, address: u32, value: u32) -> &mut Self {
        self.load(4, address).load(5, value).store(5, 4)
    }

    /// Take the vectors from the board, as the boot ROM of the console does:
    /// VECMD in the ICR of the processor.
    fn board_vectors(&mut self) -> &mut Self {
        // mov #1, r5; mov.w r5, @r4
        self.load(4, 0xFFFF_FEE0).op(0xE501).op(0x2451)
    }

    /// Add 1 to the word that Rn points at, through Rm.
    fn count(&mut self, m: u16, n: u16) -> &mut Self {
        self.op(0x6002 | m << 8 | n << 4)
            .op(0x7001 | m << 8)
            .store(m, n)
    }

    /// Count in a word for ever.
    fn count_loop(&mut self, address: u32) -> &mut Self {
        self.load(6, UNCACHED_RAM + address)
            .count(7, 6)
            .op(0xAFFB)
            .op(NOP)
    }

    fn put(mut self, rom: &mut [u8]) {
        if self.words.len() % 2 != 0 {
            self.words.push(NOP);
        }
        for (index, value) in self.literals {
            let target = u32::try_from(self.words.len() * 2).unwrap();
            let from = (u32::try_from(index * 2).unwrap() + 4) & !3;
            let distance = u16::try_from((target - from) / 4).unwrap();
            assert!(distance < 256 && self.base % 4 == 0);
            self.words[index] |= distance;
            let [a, b, c, d] = value.to_be_bytes();
            self.words.push(u16::from_be_bytes([a, b]));
            self.words.push(u16::from_be_bytes([c, d]));
        }
        for (cell, word) in rom[self.base as usize..]
            .chunks_exact_mut(2)
            .zip(self.words)
        {
            cell.copy_from_slice(&word.to_be_bytes());
        }
    }
}

/// Both processors start at the same address. The first marks the RAM, enables
/// the V-blank interrupt and switches the slave on if asked; then each counts
/// its loops. `more` goes in front of the loop of the master.
pub(super) fn rom(slave: bool, more: impl FnOnce(&mut Assembly)) -> Vec<u8> {
    let mut rom = vec![0; BOOT_ROM_BYTES as usize];
    let mut vector = |number: usize, value: u32| {
        rom[4 * number..4 * number + 4].copy_from_slice(&value.to_be_bytes());
    };
    vector(0, ENTRY);
    vector(1, 0x0600_2000);
    let handlers = [
        (11, NMIS),
        (0x40, MASTER_BLANKS),
        (0x43, SLAVE_BLANKS),
        (0x41, SLAVE_LINES),
    ];
    for (index, (number, _)) in (0_u32..).zip(handlers) {
        vector(number, 0x800 + 0x40 * index);
    }
    for (index, (_, address)) in (0_u32..).zip(handlers) {
        let mut code = Assembly::at(0x800 + 0x40 * index);
        // Save R0 and R1, count, restore them, return.
        code.op(0x2F06).op(0x2F16).load(1, UNCACHED_RAM + address);
        code.count(0, 1);
        if address == MASTER_BLANKS {
            // The SCU has masked everything with the acknowledge.
            code.load(1, 0x25FE_00A0).load(0, V_BLANK_ONLY).store(0, 1);
        }
        code.op(0x61F6).op(0x60F6).op(0x002B).op(NOP);
        code.put(&mut rom);
    }
    let mut code = Assembly::at(ENTRY);
    code.load(1, UNCACHED_RAM + STARTED)
        .op(0x6212) // mov.l @r1, r2
        .op(0x2228) // tst r2, r2
        .op(0x8902) // bt over the next three words
        .load(0, 0x600)
        .op(0x402B) // jmp @r0
        .op(NOP);
    code.op(0xE201).store(2, 1).board_vectors();
    code.poke(0x25FE_00A0, V_BLANK_ONLY);
    if slave {
        code.load(4, 0x2010_001F).op(0xE502).op(0x2450);
    }
    more(&mut code);
    code.op(0xE000).op(0x400E); // SR = 0
    code.count_loop(MASTER_LOOPS);
    code.put(&mut rom);
    let mut code = Assembly::at(0x600);
    code.load(15, 0x0600_3000)
        .board_vectors()
        .op(0xE000)
        .op(0x400E);
    code.count_loop(SLAVE_LOOPS);
    code.put(&mut rom);
    rom
}

pub(super) fn machine_in(area: Area, rom: &[u8]) -> Machine {
    Machine::new(Profile { area }, rom, START).ok().unwrap()
}

pub(super) fn machine(rom: &[u8]) -> Machine {
    machine_in(Area::Japan, rom)
}

/// Sleep with maskable interrupts disabled. The NMI handler installed by
/// `rom` counts calls in work RAM, which needs clearing on a seeded console.
pub(super) fn reset_button_rom(enable: bool) -> Vec<u8> {
    let mut image = rom(false, |_| {});
    let mut code = Assembly::at(ENTRY);
    code.poke(UNCACHED_RAM + NMIS, 0);
    if enable {
        // Write RESENAB to COMREG.
        code.load(4, 0x2010_001F).op(0xE519).op(0x2450);
    }
    code.op(0x001B).op(0xAFFD).op(NOP); // sleep, bra back, nop
    code.put(&mut image);
    image
}

pub(super) fn nmi_count(machine: &Machine) -> u32 {
    word(machine, NMIS)
}

fn word(machine: &Machine, address: u32) -> u32 {
    let at = address as usize;
    let bytes = machine.devices.hw.ram_high.bytes();
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn steps(machine: &mut Machine, count: usize) {
    for _ in 0..count {
        machine.step().unwrap();
    }
}

/// Step until `done`, at most for a fifth of a second.
pub(super) fn until(machine: &mut Machine, mut done: impl FnMut(&Machine) -> bool) {
    let limit = machine.now().edge + machine.devices.time.ticks_per_second() / 5;
    let mut steps = 0;
    while !done(machine) {
        steps += 1;
        let runs = machine.now().edge < limit && steps < 20_000_000;
        assert!(runs, "it did not happen in {steps} steps");
        machine.step().unwrap();
    }
}

/// Give the SMPC a command from outside and wait for its end.
pub(super) fn command(machine: &mut Machine, command: Command) {
    let access = Access::write(0x0010_001F, Width::Byte);
    machine.devices.transact(access, command as u32);
    until(machine, |machine| {
        machine.devices.hw.smpc.next_event().is_none()
    });
}

/// The same machine, built again from its saved form.
pub(super) fn restored(machine: &Machine, rom: &[u8]) -> Machine {
    let mut copy = self::machine(rom);
    assert_eq!(copy.load(&machine.save()), Ok(()));
    same(&copy, machine);
    copy
}

pub(super) fn same(left: &Machine, right: &Machine) {
    assert_eq!(left.devices.hw.board, right.devices.hw.board);
    // Not `assert_eq`, which would print five million bytes.
    assert!(left.save() == right.save(), "the machines differ");
    assert_eq!(left.devices.due(), right.devices.due());
}

#[test]
fn a_boot_rom_of_another_size_is_refused() {
    let profile = Profile { area: Area::Japan };
    for size in [0, 0x4_0000, 0x8_0001] {
        let refused = Machine::new(profile, &vec![0; size], START).err();
        assert_eq!(refused, Some(BootRomSize));
    }
}

#[test]
fn a_late_slave_starts_at_the_clock_of_the_master() {
    let mut machine = machine(&rom(false, |_| {}));
    steps(&mut machine, 2_000);
    // Let the slave run, and switch it off.
    command(&mut machine, Command::Sshon);
    steps(&mut machine, 2_000);
    command(&mut machine, Command::Sshoff);
    let old = reached(&machine.processors[1]);
    assert!(old > LocalTime::from_clocks(0));
    let loops = word(&machine, SLAVE_LOOPS);
    assert!(loops > 0);
    // Two clock changes meanwhile.
    let mut origin = *machine.devices.hw.board.clock.origin();
    for change in [Command::Ckchg352, Command::Ckchg320] {
        command(&mut machine, change);
        let after = *machine.devices.hw.board.clock.origin();
        assert!(after.clock() > origin.clock());
        assert_ne!(after.ticks_per_clock(), origin.ticks_per_clock());
        origin = after;
    }
    assert_eq!(reached(&machine.processors[1]), old);
    assert_eq!(word(&machine, SLAVE_LOOPS), loops);
    assert!(old < origin.clock());

    machine.devices.hw.log.clear();
    let was_off = |machine: &Machine| machine.devices.hw.board.resets[1].is_held();
    let access = Access::write(0x0010_001F, Width::Byte);
    machine.devices.transact(access, Command::Sshon as u32);
    let mut master = LocalTime::from_clocks(0);
    while was_off(&machine) {
        master = reached(&machine.processors[0]);
        machine.step().unwrap();
    }
    let on = machine.devices.hw.board.resets[1].released.unwrap();
    assert!(on >= master && on > old);
    steps(&mut machine, 2_000);
    let requests = &machine.devices.hw.log;
    let first = requests.iter().find(|entry| entry.0.master == 1).unwrap();
    // Its first request is the reset vector.
    assert_eq!(first.0.address, 0);
    assert!(first.0.clock >= on && first.0.at.edge >= origin.time_of(on).edge);
    for (request, _) in requests {
        // Never the length of a clock before the origin.
        assert!(request.clock >= origin.clock());
    }
    assert!(word(&machine, SLAVE_LOOPS) > loops);
}

#[test]
fn a_cut_between_an_interrupt_and_its_acceptance_changes_nothing() {
    let rom = rom(true, |_| {});
    for index in [0, 1] {
        let mut machine = machine(&rom);
        until(&mut machine, |machine| word(machine, SLAVE_LOOPS) > 3);
        // The V-blank changes the pins of both.
        until(&mut machine, |machine| {
            let line = machine.devices.hw.board.irl[index].level;
            // The slave also sees level 2 at each H-blank.
            line != 15 && (index == 0 || line == 15 - 6)
        });
        let line = machine.devices.hw.board.irl[index];
        let accepted = |machine: &Machine| machine.processors[index].last_interrupt();
        let before = accepted(&machine);
        let mut cuts = Vec::new();
        while accepted(&machine) == before {
            assert_eq!(machine.devices.hw.board.irl[index], line);
            let copy = restored(&machine, &rom);
            // The value that the processor sees, edge and all.
            for index in [0, 1] {
                assert_eq!(copy.pins(index), machine.pins(index));
            }
            cuts.push(copy);
            for copy in &mut cuts {
                copy.step().unwrap();
            }
            machine.step().unwrap();
        }
        assert!(cuts.len() > 2, "no cut before the acceptance");
        steps(&mut machine, 300);
        for mut copy in cuts {
            assert!(accepted(&copy).is_some());
            steps(&mut copy, 300);
            same(&copy, &machine);
        }
    }
}

#[test]
fn a_cut_while_the_slave_is_held_changes_nothing() {
    let rom = rom(false, |_| {});
    let mut machine = machine(&rom);
    steps(&mut machine, 500);
    // Held since power-on, and held again after it ran.
    for _ in 0..2 {
        assert!(machine.devices.hw.board.resets[1].is_held());
        let mut copy = restored(&machine, &rom);
        assert_eq!(copy.pins(1), machine.pins(1));
        for machine in [&mut machine, &mut copy] {
            steps(machine, 100);
            command(machine, Command::Sshon);
        }
        // Released, but it has not run yet.
        let mut released = restored(&machine, &rom);
        assert_eq!(released.pins(1), machine.pins(1));
        for machine in [&mut machine, &mut copy, &mut released] {
            steps(machine, 2_000);
        }
        same(&copy, &machine);
        same(&released, &machine);
        assert!(word(&machine, SLAVE_LOOPS) > 0);
        command(&mut machine, Command::Sshoff);
    }
}

/// Write `value` into a saved machine. The board comes first, and its clock and
/// its NMI line are the first two fields.
fn forged(machine: &Machine, at: usize, value: &[u8]) -> Vec<u8> {
    let mut saved = machine.save();
    saved[at..at + value.len()].copy_from_slice(value);
    saved
}

const ORIGIN_TICK: usize = 0;
const WAITING_CHANGE: usize = 32;
const NMI_HIGH: usize = 33;
const NMI_CHANGED: usize = 34;

#[test]
fn a_forged_clock_or_nmi_line_is_refused() {
    let rom = rom(true, |_| {});
    let mut machine = machine(&rom);
    steps(&mut machine, 5_000);
    let other = restored(&machine, &rom);
    steps(&mut machine, 1_000);
    let before = machine.save();
    let horizon = machine.devices.time.horizon();
    for (at, value) in [
        // The clock: no sum of clock lengths, and no such setting.
        (ORIGIN_TICK, &1_u64.to_be_bytes()[..]),
        (WAITING_CHANGE, &[3][..]),
        // The line: a change after the end of time, and one off a clock edge.
        (NMI_CHANGED, &horizon.to_be_bytes()[..]),
        (NMI_HIGH, &[0, 0, 0, 0, 0, 0, 0, 0, 1][..]),
    ] {
        assert!(machine.load(&forged(&other, at, value)).is_err());
        assert!(machine.save() == before, "a refused state left a trace");
    }
    // The offsets are right: the same places take a good value.
    let line = forged(&other, NMI_HIGH, &[1, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(machine.load(&line), Ok(()));
    let clock = forged(&other, WAITING_CHANGE, &[1]);
    assert_eq!(machine.load(&clock), Ok(()));
    machine.step().unwrap();
    assert!(!machine.devices.hw.board.clock.is_waiting());
}

#[test]
fn restore_checks_nmi_history_even_when_the_board_and_master_agree() {
    let rom = rom(false, |_| {});
    let mut live = machine(&rom);
    steps(&mut live, 100);
    let before = live.save();

    // At clock zero only the first fall is possible. Present the same
    // received edge to the CPU so agreement alone cannot reject the image.
    for previous in [1, u64::MAX - 2, u64::MAX - 1, 0] {
        let mut source = machine(&rom);
        let mut pins = source.pins(0);
        let mut bytes = Bytes(Vec::new());
        top_bus::Received {
            edge_id: previous,
            ..top_sh7604::Inputs::NMI_HIGH
        }
        .put(&mut bytes);
        pins.nmi.get(&mut bytes.0.as_slice()).unwrap();
        crate::processor::drive_nmi(
            &mut source.processors[0],
            &mut pins,
            false,
            LocalTime::from_clocks(0),
        );
        source.devices.hw.board.nmi = pins.nmi;
        assert_eq!(pins.nmi.edge_id(), previous + 1);
        assert_eq!(source.processors[0].state().nmi_seen(), pins.nmi.edge_id());
        let result = live.load(&source.save());
        if previous == 0 {
            assert_eq!(result, Ok(()));
        } else {
            assert_eq!(result, Err(StateError::InvalidScalar));
            assert!(
                live.save() == before,
                "rejected NMI history changed the running machine"
            );
        }
    }
}

#[test]
fn a_state_of_another_length_or_with_a_forged_board_is_refused() {
    let rom = rom(true, |_| {});
    let mut machine = machine(&rom);
    steps(&mut machine, 5_000);
    let saved = machine.save();
    let other = self::machine(&rom);
    let before = other.save();
    let mut other = other;
    assert!(other.load(&saved[..saved.len() - 1]).is_err());
    let mut long = saved.clone();
    long.push(0);
    assert!(other.load(&long).is_err());
    let refuse = |forge: fn(&mut Scalars)| {
        let mut scalars = Box::new(machine.scalars());
        assert!(Machine::validate(&scalars, &machine.params).is_ok());
        forge(&mut scalars);
        assert!(Machine::validate(&scalars, &machine.params).is_err());
    };
    refuse(|scalars| scalars.board.irl[1].level = 16);
    refuse(|scalars| scalars.board.resets[0].hold(LocalTime::from_clocks(0)));
    refuse(|scalars| scalars.board.resets[1].line.level = 2);
    refuse(|scalars| scalars.board.dma_at = Some(LocalTime::from_clocks(0)));
    refuse(|scalars| scalars.board.draw_at = Some(LocalTime::from_clocks(0)));
    refuse(|scalars| scalars.board.now = LocalTime::from_clocks(u64::MAX));
    refuse(|scalars| scalars.board.b_bus_busy = 1_000);
    refuse(|scalars| scalars.board.pads[0] = 1);
    refuse(|scalars| scalars.master.now += 1);
    refuse(|scalars| scalars.vdp2.line = 1_000);
    assert!(other.save() == before, "a refused state left a trace");
}

#[test]
fn the_last_step_before_the_horizon_is_followed_by_an_error() {
    for area in [Area::Japan, Area::EuropePal] {
        let rom = rom(true, |_| {});
        let mut machine = machine_in(area, &rom);
        steps(&mut machine, 2_000);
        let time = machine.devices.time;
        let margin = crate::machine::ROOM * time.line();
        // Move the relation of the clocks to the board, so that a few lines are
        // left. A machine gets here by itself after a year.
        let board = &mut machine.devices.hw.board;
        let at = board.now.max(board.bus_free);
        board.clock.put_off(at, margin + 3 * time.line(), time);
        machine.devices.restored();
        let start = machine.now();
        assert!(time.is_live(start));
        let mut count = 0;
        let before = loop {
            // The save is slow, so take it only for the steps near the end.
            let left = time.horizon() - machine.now().edge;
            let before = (left < margin + time.line() / 4).then(|| machine.save());
            if machine.step().is_err() {
                break before.expect("the error comes near the end");
            }
            count += 1;
            assert!(time.is_live(machine.now()));
        };
        assert!(count > 100, "it stopped after {count} steps");
        // It got through the lines that were left, and nothing moves any more.
        assert!(machine.now().edge - start.edge > 2 * time.line());
        assert!(time.horizon() - machine.now().edge < margin + time.line());
        assert_eq!(machine.step(), Err(Horizon));
        assert_eq!(machine.run_until(Time::saturn(u64::MAX)), Err(Horizon));
        assert!(machine.save() == before, "the refused step left a trace");
    }
}

#[test]
fn both_processors_count_the_same_way_every_time() {
    let rom = rom(true, |_| {});
    let mut first = machine(&rom);
    let mut second = machine(&rom);
    let field = Time::saturn(263 * first.devices.time.line());
    first.run_until(field).unwrap();
    // The second is cut and restored on its way.
    for part in 1..=8 {
        second
            .run_until(Time::saturn(field.edge / 8 * part))
            .unwrap();
        second = restored(&second, &rom);
    }
    second.run_until(field).unwrap();
    same(&first, &second);
    let [master, slave] = [MASTER_LOOPS, SLAVE_LOOPS].map(|at| word(&first, at));
    // The same loop on one bus, and the slave starts later and serves H-blanks.
    let fits = master > 1_000 && slave > 500 && slave < master;
    assert!(fits, "{master} and {slave} loops");
    // Nobody is granted the bus while another has it.
    let mut free = LocalTime::from_clocks(0);
    for (request, start) in &first.devices.hw.log {
        assert!(*start >= free && *start >= request.clock);
        free = *start;
    }
}

#[test]
fn a_vertical_blank_reaches_both_processors() {
    let rom = rom(true, |_| {});
    let mut machine = machine(&rom);
    let field = 263 * machine.devices.time.line();
    machine.run_until(Time::saturn(3 * field)).unwrap();
    assert_eq!(word(&machine, MASTER_BLANKS), 3);
    // Its pins keep the level as long as the blank lasts.
    assert!(word(&machine, SLAVE_BLANKS) > 3);
    assert!(word(&machine, SLAVE_LINES) > 3 * 200);
    assert_eq!(word(&machine, NMIS), 0);
}

#[test]
fn a_button_nmi_and_a_command_can_share_a_blank_edge() {
    // At the eighth NTSC V-blank-in a 4 MHz edge rounds up to the
    // very same system clock as the VDP2 edge. Hold from the sixth.
    for command in [Command::Sshon, Command::Nmireq] {
        let mut machine = machine(&reset_button_rom(true));
        let time = machine.devices.time;
        let clock = time.system_clock(SaturnClock::Dots320);
        let field = 263 * time.line();
        let blank = (223 * 427 + 347) * 4 * clock + 7 * field;
        let period = time.smpc_clock();
        assert!(blank % period < clock);
        machine.run_until(Time::saturn(5 * field)).unwrap();
        machine.set_reset_button(true);

        let duration = top_saturn::profile::COMMAND_PERIODS[command.index()];
        let start = Time::saturn((blank / period - u64::from(duration)) * period);
        machine.run_until(start).unwrap();
        let at = machine.devices.hw.board.clock.origin().clock_at(start);
        assert!(machine.devices.reach(at, false));
        machine
            .devices
            .transact(Access::write(0x0010_001F, Width::Byte), command as u32);
        machine.run_until(Time::saturn(blank)).unwrap();
        assert_eq!(machine.devices.hw.smpc.state().button_blanks, 2);
        assert_eq!(machine.devices.hw.board.nmi.edge_id(), 0);
        machine.step().unwrap();
        let hw = &machine.devices.hw;
        assert_eq!(hw.board.now.clocks() * clock, blank);
        assert_eq!(hw.smpc.state().button_blanks, 4);
        assert_eq!(hw.smpc.next_event(), None);
        assert_eq!(hw.board.nmi.edge_id(), 1);
        assert_eq!(hw.board.resets[1].is_held(), command != Command::Sshon);
    }
}

#[test]
fn a_request_that_is_masked_before_the_acknowledge_is_still_delivered() {
    const GO: u32 = 0x30;
    let rom = rom(false, |code| {
        // Wait for a word in the RAM, with the interrupts off in the processor.
        code.load(1, UNCACHED_RAM + GO);
        code.op(0x6012).op(0x2008).op(0x89FC); // mov.l @r1, r0; tst r0, r0; bt
    });
    let mut machine = machine(&rom);
    until(&mut machine, |machine| {
        machine.devices.hw.board.irl[0].level == 0
    });
    // Everything goes on long before the next blank, so there is one request.
    let end = machine.now().edge + 20 * machine.devices.time.line();
    let mask = Access::write(0x05FE_00A0, Width::Long);
    machine.devices.transact(mask, 0xBFFF);
    assert_eq!(machine.devices.scu.state().mask, 0xBFFF);
    assert_eq!(machine.devices.hw.board.irl[0].level, 0);
    assert_eq!(word(&machine, MASTER_BLANKS), 0);
    assert!(machine.devices.hw.ram_high.write(GO as usize, &[1; 4]));
    until(&mut machine, |machine| word(machine, MASTER_LOOPS) > 3);
    assert!(machine.now().edge < end);
    assert_eq!(word(&machine, MASTER_BLANKS), 1);
}

#[test]
fn a_clock_change_ends_with_one_nmi_and_keeps_the_line_time() {
    let rom = rom(false, |_| {});
    let mut machine = machine(&rom);
    steps(&mut machine, 1_000);
    let line = |machine: &mut Machine| {
        let edge = |machine: &mut Machine| {
            until(machine, |machine| machine.devices.hw.vdp2.hblank());
            until(machine, |machine| !machine.devices.hw.vdp2.hblank());
            // The access of the same step can lie some clocks after the edge.
            let hw = &machine.devices.hw;
            let dot = hw.board.now.clocks() / 4 - u64::from(hw.vdp2.state().dot);
            let start = LocalTime::from_clocks(4 * dot);
            hw.board.clock.origin().time_of(start).edge
        };
        let first = edge(machine);
        edge(machine) - first
    };
    let time = machine.devices.time;
    assert_eq!(line(&mut machine), time.line());
    command(&mut machine, Command::Ckchg352);
    let slow = time.system_clock(SaturnClock::Dots320);
    let origin = machine.devices.hw.board.clock.origin();
    assert_ne!(origin.ticks_per_clock(), slow);
    steps(&mut machine, 1_000);
    assert_eq!(word(&machine, NMIS), 1);
    // The program chooses the wider picture that belongs to this clock.
    machine
        .devices
        .transact(Access::write(0x05F8_0000, Width::Word), 0x0001);
    line(&mut machine);
    assert_eq!(line(&mut machine), time.line());
    steps(&mut machine, 1_000);
    assert_eq!(word(&machine, NMIS), 1);
    command(&mut machine, Command::Nmireq);
    steps(&mut machine, 1_000);
    assert_eq!(word(&machine, NMIS), 2);
}

/// Start a transfer of level 0 with `bytes` bytes.
pub(super) fn transfer(code: &mut Assembly, read: u32, write: u32, bytes: u32) {
    code.poke(0x25FE_0000, read)
        .poke(0x25FE_0004, write)
        .poke(0x25FE_0008, bytes)
        .poke(0x25FE_000C, 0x101)
        .poke(0x25FE_0014, 7)
        .poke(0x25FE_0010, 0x101);
}

/// A long transfer and a loop, without a look at the RAM: it is not empty on
/// the kernel.
pub(super) fn transfer_rom() -> Vec<u8> {
    let mut rom = rom(false, |_| {});
    let mut code = Assembly::at(ENTRY);
    transfer(&mut code, 0x0601_0000, 0x05C0_0000, 0x2000);
    code.count_loop(MASTER_LOOPS);
    code.put(&mut rom);
    rom
}

/// Put red and green in the draw buffer, select direct RGB and priority 1,
/// turn on the display, then sleep. As above, do not depend on zeroed RAM.
pub(super) fn video_rom(mode: u16) -> Vec<u8> {
    let mut image = rom(false, |_| {});
    let mut code = Assembly::at(ENTRY);
    code.poke(0x25C8_0000, 0x801F_83E0)
        .poke(0x25F8_00E0, 0x0020_0000)
        .poke(0x25F8_00F0, 0x0001_0000)
        .poke(0x25F8_0000, u32::from(mode | 0x8000) << 16)
        .op(0x001B);
    code.count_loop(MASTER_LOOPS);
    code.put(&mut image);
    image
}

fn dma_runs(machine: &Machine) -> bool {
    machine.devices.hw.board.dma_at.is_some()
}

#[test]
fn a_transfer_from_the_work_ram_stops_the_processors() {
    let rom = rom(true, |code| {
        transfer(code, 0x0601_0000, 0x05C0_0000, 0x100);
    });
    let mut machine = machine(&rom);
    let image: Vec<u8> = (0..=255).collect();
    assert!(machine.devices.hw.ram_high.write(0x1_0000, &image));
    until(&mut machine, dma_runs);
    let start = machine.devices.dma_start().unwrap();
    machine.devices.hw.log.clear();
    let mut copies: Vec<Box<Machine>> = Vec::new();
    let mut units = 0;
    let mut end = start;
    while dma_runs(&machine) {
        if units % 16 == 5 {
            copies.push(Box::new(restored(&machine, &rom)));
        }
        machine.step().unwrap();
        for copy in &mut copies {
            copy.step().unwrap();
        }
        units += 1;
        end = machine.devices.hw.board.bus_free;
    }
    // 64 long words, each two halves for the VDP1 (U-4831).
    assert_eq!(end, start.after(64 * 2));
    assert_eq!(&machine.devices.hw.vdp1.vram()[..256], &image[..]);
    assert_eq!(machine.devices.scu.state().status & 1 << 11, 1 << 11);
    assert!(machine.devices.hw.log.is_empty());
    until(&mut machine, |machine| !machine.devices.hw.log.is_empty());
    assert!(machine.devices.hw.log[0].1 >= end);
    assert!(!copies.is_empty());
    let target = Time::saturn(machine.now().edge + machine.devices.time.line());
    machine.run_until(target).unwrap();
    for mut copy in copies {
        copy.run_until(target).unwrap();
        same(&copy, &machine);
    }
}

#[test]
fn a_transfer_between_the_outer_buses_leaves_the_processors_running() {
    let rom = rom(false, |code| {
        transfer(code, 0x0200_0000, 0x05E0_0000, 0x1000);
    });
    let mut machine = machine(&rom);
    until(&mut machine, dma_runs);
    machine.devices.hw.log.clear();
    let start = machine.devices.dma_start().unwrap();
    until(&mut machine, |machine| !dma_runs(machine));
    let end = machine.devices.hw.board.scu_free;
    assert!(end > start.after(1024));
    // The empty cartridge slot reads as ones.
    assert!(
        machine.devices.hw.vdp2.vram()[..0x1000]
            .iter()
            .all(|&byte| byte == 0xFF)
    );
    assert_eq!(machine.devices.hw.vdp2.vram()[0x1000], 0);
    let log = &machine.devices.hw.log;
    let inside = log.iter().filter(|(_, at)| *at > start && *at < end);
    assert!(inside.count() > 100);
}

#[test]
fn an_illegal_direct_scu_dma_delivers_vector_4c_to_the_master() {
    const ILLEGAL_COUNT: u32 = 0x30;
    const SRC_OFFSET: u32 = 0x100;
    const DST_OFFSET: u32 = 0x200;
    const HANDLER: u32 = 0x900;
    const ILLEGAL_ONLY: u32 = 0xBFFF & !(1 << 12);

    let mut image = rom(false, |code| {
        code.poke(UNCACHED_RAM + ILLEGAL_COUNT, 0)
            .poke(UNCACHED_RAM + SRC_OFFSET, 0xDEAD_BEEF)
            .poke(UNCACHED_RAM + DST_OFFSET, 0x1122_3344)
            .poke(0x25FE_00A0, ILLEGAL_ONLY);
        // Same-bus C->C direct transfer is illegal (R-07 consensus).
        transfer(code, 0x0600_0000 + SRC_OFFSET, 0x0600_0000 + DST_OFFSET, 16);
    });
    // Install external vector 0x4C (DMA-illegal, level 3).
    image[4 * 0x4C..4 * 0x4C + 4].copy_from_slice(&HANDLER.to_be_bytes());
    let mut handler = Assembly::at(HANDLER);
    handler
        .op(0x2F06)
        .op(0x2F16)
        .load(1, UNCACHED_RAM + ILLEGAL_COUNT)
        .count(0, 1)
        .op(0x61F6)
        .op(0x60F6)
        .op(0x002B)
        .op(NOP);
    handler.put(&mut image);

    let mut machine = machine(&image);
    until(&mut machine, |machine| word(machine, MASTER_LOOPS) > 10);
    assert_eq!(word(&machine, ILLEGAL_COUNT), 1);
    assert_eq!(word(&machine, DST_OFFSET), 0x1122_3344);
    assert!(!dma_runs(&machine));
    assert_eq!(machine.devices.scu.state().status & (1 << 11), 0);
}

#[test]
fn scu_dma_bus_classification_matches_saturn_memory_map() {
    use top_saturn::map::{Bus, Region, decode};
    use top_scu::dma::{on_a_bus, on_b_bus, on_c_bus};

    let boundaries = [
        0x0000_0000,
        0x001F_FFFF,
        0x0020_0000,
        0x002F_FFFF,
        0x01FF_FFFF,
        0x0200_0000,
        0x058F_FFFF,
        0x0590_0000,
        0x059F_FFFF,
        0x05A0_0000,
        0x05CF_FFFF,
        0x05D8_0000,
        0x05E0_0000,
        0x05FB_FFFF,
        0x05FC_0000,
        0x05FD_FFFF,
        0x05FE_0000,
        0x05FF_FFFF,
        0x0600_0000,
        0x07FF_FFFF,
    ];
    for address in boundaries {
        let region = decode(address);
        // 0x05D8_0000..=0x05DF_FFFF is a hole inside the B-bus decode range (R-07 M1/Y1).
        let in_b_hole = (0x05D8_0000..=0x05DF_FFFF).contains(&address);
        assert_eq!(
            on_a_bus(address),
            region.bus() == Some(Bus::ABus),
            "A-bus {address:08X}"
        );
        assert_eq!(
            on_b_bus(address),
            region.bus() == Some(Bus::BBus) || in_b_hole,
            "B-bus {address:08X}"
        );
        assert_eq!(
            on_c_bus(address),
            matches!(region, Region::WorkRamHigh(_)),
            "C-bus {address:08X}"
        );
    }
}

#[test]
fn an_input_capture_reaches_the_other_processor() {
    let mut machine = machine(&rom(true, |_| {}));
    until(&mut machine, |machine| word(machine, SLAVE_LOOPS) > 3);
    let capture = |machine: &Machine, index: usize| {
        let cpu = &machine.processors[index];
        cpu.state().peripherals.frt_count_capture().1
    };
    assert_eq!([0, 1].map(|index| capture(&machine, index)), [0, 0]);
    for (address, index) in [(0x0100_0000, 1), (0x0180_0000, 0)] {
        let access = Access::write(address, Width::Word);
        machine.devices.transact(access, 0xFFFF);
        machine.step().unwrap();
        assert_ne!(capture(&machine, index), 0);
        assert_eq!(capture(&machine, 0) != 0, index == 0);
    }
}

/// Set up channel 0 of the DMA controller in the processor for `longs` long
/// words in one burst, count `rounds` rounds from the cache, and start it from
/// there. The bus can be in other hands by then.
fn burst(code: &mut Assembly, read: u32, write: u32, longs: u32, rounds: u32) {
    code.poke(0xFFFF_FF80, read)
        .poke(0xFFFF_FF84, write)
        .poke(0xFFFF_FF88, longs)
        .poke(0xFFFF_FFB0, 1);
    // mov #0x11, r5; mov.b r5, @r4: purge and enable the cache.
    code.load(4, 0xFFFF_FE92).op(0xE511).op(0x2450);
    code.load(4, 0xFFFF_FF8C).load(5, 0x5A11).load(2, rounds);
    // The loop and the start share a cache line.
    while code.words.len() % 8 != 0 {
        code.op(NOP);
    }
    code.op(0x4210).op(0x8BFD).store(5, 4); // dt r2; bf; mov.l r5, @r4
    for _ in 0..5 {
        code.op(NOP);
    }
}

#[test]
fn two_bursts_that_meet_on_one_clock_both_end() {
    // The transfer of the SCU keeps the outer buses, so the burst of the master
    // begins and waits. Meanwhile that of the slave begins in the work RAM. At
    // the end of the transfer both want the bus on the same clock.
    const MASTER_BYTES: usize = 0x1000;
    const SLAVE_BYTES: usize = 0x1_0000;
    let longs = |bytes: usize| u32::try_from(bytes / 4).unwrap();
    let mut rom = rom(true, |code| {
        transfer(code, 0x0200_0000, 0x05E0_0000, 0x8000);
        burst(code, 0x0601_0000, 0x05C0_0000, longs(MASTER_BYTES), 100);
    });
    let mut slave = Assembly::at(0x600);
    slave.load(15, 0x0600_3000);
    burst(
        &mut slave,
        0x0601_0000,
        0x0602_0000,
        longs(SLAVE_BYTES),
        3_000,
    );
    slave.count_loop(SLAVE_LOOPS);
    rom[0x600..0x800].fill(0);
    slave.put(&mut rom);
    let mut machine = machine(&rom);
    let image: Vec<u8> = (0..=255).cycle().take(SLAVE_BYTES).collect();
    assert!(machine.devices.hw.ram_high.write(0x1_0000, &image));
    let keeps = |machine: &Machine| {
        machine
            .processors
            .each_ref()
            .map(top_sh7604::Sh7604::dma_retains_bus)
    };
    until(&mut machine, |machine| keeps(machine) == [true; 2]);
    until(&mut machine, |machine| !dma_runs(machine));
    assert_eq!(keeps(&machine), [true; 2]);
    let mut copy = restored(&machine, &rom);
    until(&mut machine, |machine| keeps(machine) == [false; 2]);
    let vram = machine.devices.hw.vdp1.vram();
    let ram = machine.devices.hw.ram_high.bytes();
    assert!(vram[..MASTER_BYTES] == image[..MASTER_BYTES], "the master");
    assert!(ram[0x2_0000..][..SLAVE_BYTES] == image, "the slave");
    copy.run_until(machine.now()).unwrap();
    let target = Time::saturn(machine.now().edge + machine.devices.time.line());
    machine.run_until(target).unwrap();
    copy.run_until(target).unwrap();
    same(&copy, &machine);
}

#[test]
fn the_clock_counts_the_seconds_of_the_machine() {
    let rom = rom(false, |_| {});
    let profile = Profile { area: Area::Japan };
    let mut machine = machine(&rom);
    let second = machine.devices.time.ticks_per_second();
    machine.run_until(Time::saturn(second / 10)).unwrap();
    // A machine that was off for some seconds, from the battery of the first.
    let resumed = |now| {
        let start = Start {
            now,
            away: Some(3 * 86_400 + 5),
            kept: Some(machine.clock_battery()),
        };
        Machine::new(profile, &rom, start).ok().unwrap()
    };
    let mut later = resumed(CivilTime::Y2000);
    assert_eq!(
        later.clock_battery().clock,
        [0x20, 0x00, 0x21, 0x04, 0, 0, 5]
    );
    // With seconds away the date of the host makes no difference.
    let mut other = resumed(CivilTime::MAX);
    same(&later, &other);
    for machine in [&mut later, &mut other] {
        // Not the whole second, to be quick.
        machine.devices.hw.smpc.advance_clock(32_000);
        let rest = 768 * machine.devices.time.smpc_rtc_clock();
        machine
            .run_until(Time::saturn(rest - second / 1_000))
            .unwrap();
        assert_eq!(machine.clock_battery().clock[6], 0x05);
        machine
            .run_until(Time::saturn(rest + second / 1_000))
            .unwrap();
        assert_eq!(machine.clock_battery().clock[6], 0x06);
        assert_eq!(machine.date_writes(), 0);
    }
    same(&later, &other);
}

#[test]
fn the_master_can_poll_cmok_and_read_hardware_information_across_a_save() {
    const CD: u32 = 0x2589_0000;
    let image = rom(false, |code| {
        use top_cdblock::reg;
        code.load(1, CD + reg::HIRQ)
            .op(0xE5FE) // mov #-2, r5
            .op(0x2151) // mov.w r5, @r1 (clear CMOK)
            .load(4, CD + reg::CR1)
            .load(5, 0x0100)
            .op(0x2451) // mov.w r5, @r4
            .load(4, CD + reg::CR4)
            .op(0xE500)
            .op(0x2451)
            .op(0x6011) // mov.w @r1, r0
            .op(0xC801) // tst #1, r0
            .op(0x89FC) // bt back to the read
            .op(0x6041) // mov.w @r4, r0
            .load(1, UNCACHED_RAM + 0x30)
            .store(0, 1);
    });
    let mut live = machine(&image);
    until(&mut live, |m| m.cd().state().command_waits);
    // Clearing CMOK leaves the other reset factors, including ESEL, set.
    assert_eq!(live.cd().state().hirq, 0x0BE0);
    let mut restored = machine(&image);
    restored.load(&live.save()).unwrap();
    for m in [&mut live, &mut restored] {
        steps(m, 1_000);
        assert_eq!(word(m, 0x30), 0x0600);
        assert!(m.cd().state().response_read);
        assert!(word(m, MASTER_LOOPS) > 0);
    }
    assert_eq!(restored.save(), live.save());
}

// ST-040-R4-051795 §§4.1–4.7. The test borrows the unmodified boot
// objects from the supplied firmware at runtime. Both 1.01a and 1.01
// have the comparison table at these offsets. No media leaves memory.
fn boot_disc(rom: &[u8], area: Area) -> top_disc::CdMedia {
    application_disc(rom, area, false)
}

fn application_disc(rom: &[u8], area: Area, first_read: bool) -> top_disc::CdMedia {
    let mut sectors = vec![
        top_disc::CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        350
    ];
    let mut ip = [0u8; 4096];
    ip[..0xe0].fill(b' ');
    ip[..16].copy_from_slice(top_saturn::system_area::HARDWARE_ID);
    ip[0x40] = Profile { area }.area_symbol();
    ip[0xe0..0xe4].copy_from_slice(&0x1000u32.to_be_bytes());
    ip[0x100..0xe00].copy_from_slice(&rom[0x6200..0x6f00]);
    let area_code = if area == Area::Japan { 0x6f00 } else { 0x6f40 };
    ip[0xe00..0xe20].copy_from_slice(&rom[area_code..area_code + 32]);
    // The application draws alternating yellow and blue lines with VDP2
    // and leaves a marker outside the system area before looping.
    let mut code = Assembly::at(if first_read { 0 } else { 0xe20 });
    code.load(4, 0xf0)
        .op(0x440e)
        .poke(0x25f8_0020, 0)
        .poke(0x25f8_0110, 0)
        .poke(0x25f8_00f0, 0)
        .poke(0x25f8_00f4, 0)
        .load(4, 0x25e0_0400)
        .load(5, 0x03ff_7c00)
        .op(0xe670) // mov #112,r6
        .store(5, 4)
        .op(0x7404) // add #4,r4
        .op(0x4610) // dt r6
        .op(0x8bfb) // bf back to the store
        .poke(0x25f8_00ac, 0x8000_0200)
        .poke(0x25f8_0000, 0x8000_0000)
        .poke(0x260f_0000, 0x5ca1_ab1e)
        .op(0xaffe)
        .op(NOP);
    let mut program = [0; 2048];
    if first_read {
        const ADDRESS: u32 = 0x0604_0000;
        ip[0xf0..0xf4].copy_from_slice(&ADDRESS.to_be_bytes());
        let mut jump = Assembly::at(0xe20);
        jump.load(4, ADDRESS).op(0x442b).op(NOP); // jmp @r4
        jump.put(&mut ip);
        code.put(&mut program);
    } else {
        code.put(&mut ip);
    }
    for (i, s) in sectors.iter_mut().enumerate().skip(150) {
        s.raw = top_disc::cook_gdrom_mode1(
            if i < 152 {
                &ip[(i - 150) * 2048..(i - 149) * 2048]
            } else {
                &[0; 2048]
            },
            u32::try_from(i).unwrap(),
        )
        .unwrap();
    }
    install_root(&mut sectors, first_read.then_some(&program));
    top_disc::CdMedia::new(
        vec![top_disc::CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]
        .into_boxed_slice(),
        350,
    )
    .unwrap()
    .with_sectors(sectors.into_boxed_slice())
    .unwrap()
}

fn install_root(sectors: &mut [top_disc::CdSector], program: Option<&[u8; 2048]>) {
    let mut descriptor = [0; 2048];
    descriptor[..7].copy_from_slice(b"\x01CD001\x01");
    descriptor[80..84].copy_from_slice(&200u32.to_le_bytes());
    descriptor[84..88].copy_from_slice(&200u32.to_be_bytes());
    descriptor[120..132].copy_from_slice(&[1, 0, 0, 1, 1, 0, 0, 1, 0, 8, 8, 0]);
    let mut root = [0u8; 2048];
    root[0] = 34;
    root[2..6].copy_from_slice(&18u32.to_le_bytes());
    root[6..10].copy_from_slice(&18u32.to_be_bytes());
    root[10..14].copy_from_slice(&2048u32.to_le_bytes());
    root[14..18].copy_from_slice(&2048u32.to_be_bytes());
    root[25] = 2;
    root[28..33].copy_from_slice(&[1, 0, 0, 1, 1]);
    root.copy_within(..34, 34);
    root[67] = 1;
    if let Some(program) = program {
        let entry = &mut root[68..112];
        entry[0] = 44;
        entry[2..6].copy_from_slice(&19u32.to_le_bytes());
        entry[6..10].copy_from_slice(&19u32.to_be_bytes());
        entry[10..14].copy_from_slice(&2048u32.to_le_bytes());
        entry[14..18].copy_from_slice(&2048u32.to_be_bytes());
        entry[28..33].copy_from_slice(&[1, 0, 0, 1, 11]);
        entry[33..].copy_from_slice(b"START.BIN;1");
        sectors[169].raw = top_disc::cook_gdrom_mode1(program, 169).unwrap();
    }
    descriptor[156..190].copy_from_slice(&root[..34]);
    sectors[166].raw = top_disc::cook_gdrom_mode1(&descriptor, 166).unwrap();
    descriptor.fill(0);
    descriptor[..7].copy_from_slice(b"\xffCD001\x01");
    sectors[167].raw = top_disc::cook_gdrom_mode1(&descriptor, 167).unwrap();
    sectors[168].raw = top_disc::cook_gdrom_mode1(&root, 168).unwrap();
}

#[test]
fn bios_boots_a_resident_system_area_and_draws_the_application_field() {
    check_application(false);
}

#[test]
fn bios_boots_the_first_read_file_and_draws_the_application_field() {
    check_application(true);
}

fn check_application(first_read: bool) {
    extern crate std;
    use crate::{Launch, Model, Saturn, SaturnExt, Video};
    use core::num::NonZeroU64;
    use top_bus::av::{PixelCode, SourceId};
    use top_core::{Play, RunOutcome};
    for (variable, area) in [
        ("TOP_SATURN_US_101A", Area::NorthAmerica),
        ("TOP_SATURN_JP_101", Area::Japan),
    ] {
        let Some(path) = std::env::var_os(variable) else {
            continue;
        };
        std::eprintln!("Cold boot with {area:?} firmware");
        let rom = std::fs::read(path).unwrap();
        let revision = Model::Sega(area).firmware().identify(&rom).unwrap();
        assert_eq!(
            revision.version,
            if area == Area::Japan { "1.01" } else { "1.01a" },
            "{variable}"
        );
        let launch = Launch {
            profile: Profile { area },
            boot_rom: &rom,
            start: START,
            backup: None,
        };
        let mut disc = application_disc(&rom, area, first_read);
        if first_read {
            disc = disc
                .clone()
                .with_frame_source(alloc::sync::Arc::new(disc))
                .unwrap();
        }
        let mut system = Saturn::power_on_with_disc(launch, Some(disc), NonZeroU64::MIN).unwrap();
        let mut recovery = system.slot();
        let target = Time::saturn(850 * system.machine().field_ticks());
        assert_eq!(
            system.run_until(&mut Play, target, &mut recovery),
            RunOutcome::Reached(target)
        );
        assert_eq!(word(system.machine(), 0x000f_0000), 0x5ca1_ab1e, "{area:?}");
        let mut video = Video::default();
        system
            .run_saturn_field(850, &mut video, &mut recovery)
            .unwrap();
        let field = system
            .run_saturn_field(851, &mut video, &mut recovery)
            .unwrap();
        for rgb in [[248, 248, 0], [0, 0, 248]] {
            let colour = PixelCode::rgb888(SourceId::SaturnVdp2, Some(rgb));
            let count = field.codes.iter().filter(|&&c| c == colour).count();
            assert_eq!(count, 112 * 320, "{area:?} {rgb:?}");
        }
        std::eprintln!("{area:?} application marker and both colours verified");
    }
}

#[test]
fn the_scu_takes_two_words_from_the_lower_cd_mirror() {
    let rom = rom(false, |code| transfer(code, 0x0581_8000, 0x0601_0000, 4));
    let mut system = machine(&rom);
    let media = boot_disc(&rom, Area::Japan);
    system.devices.hw.cd = top_cdblock::CdBlock::with_disc(media).unwrap();
    let cd = &mut system.devices.hw.cd;
    cd.write(top_cdblock::reg::CR1, 0x0200);
    cd.write(top_cdblock::reg::CR4, 0);
    cd.advance(84 + 128);
    let peek = |at| {
        u32::from_be_bytes(core::array::from_fn(|i| {
            system.peek_board_byte(at + u32::try_from(i).unwrap())
        }))
    };
    assert_eq!(peek(0x0589_0000), 0x4100_4100);
    assert_eq!(peek(0x0581_8000), 0x4100_0096);
    until(&mut system, dma_runs);
    until(&mut system, |m| !dma_runs(m));
    assert_eq!(word(&system, 0x1_0000), 0x4100_0096);
    assert_eq!(system.cd().peek(top_cdblock::reg::DATATRNS), Some(0xffff));
}

#[test]
fn the_disc_survives_power_cycles_and_is_part_of_the_file_identity() {
    use crate::{Launch, Saturn, SaturnExt};
    use core::num::NonZeroU64;
    use top_state::file::FileMachine;
    let rom = reset_button_rom(false);
    let boot = |disc| {
        Saturn::power_on_with_disc(
            Launch {
                profile: Profile { area: Area::Japan },
                boot_rom: &rom,
                start: START,
                backup: None,
            },
            disc,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let disc = boot_disc(&rom, Area::Japan);
    let original = boot(Some(disc.clone()));
    let streamed = disc
        .clone()
        .with_frame_source(alloc::sync::Arc::new(disc))
        .unwrap();
    let mut provider = boot(Some(streamed));
    assert_eq!(original.machine().prior_file_fingerprint(17), None);
    let prior = original.machine().prior_file_fingerprint(18).unwrap();
    assert_eq!(provider.machine().prior_file_fingerprint(18), Some(prior));
    assert_ne!(boot(None).machine().prior_file_fingerprint(18), Some(prior));
    let mut scratch = original.state_scratch();
    let (size, count) = original.saturn_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; size];
    let len = original.saturn_save_file(&mut bytes, &mut scratch).unwrap();
    let mut cycle = original.saturn_power_cycle().unwrap();
    assert!(cycle.machine().cd().disc().is_some());
    let mut directory = top_state::file::Directory::new(count);
    cycle
        .saturn_load_file(&bytes[..len], &mut scratch, &mut directory)
        .unwrap();
    provider
        .saturn_load_file(&bytes[..len], &mut scratch, &mut directory)
        .unwrap();
    for disc in [None, Some(boot_disc(&rom, Area::NorthAmerica))] {
        let mut other = boot(disc);
        assert!(
            other
                .saturn_load_file(&bytes[..len], &mut scratch, &mut directory)
                .is_err()
        );
    }
}
