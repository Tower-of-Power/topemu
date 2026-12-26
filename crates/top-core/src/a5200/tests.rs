// SPDX-License-Identifier: MPL-2.0

extern crate std;

use alloc::{format, vec, vec::Vec};
use core::num::NonZeroU64;
use std::{env, fs, path::PathBuf};

use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_6502::{Cpu, Lines, Registers, Timing};
use top_antic::{Beam, PmDelivery, PmTarget};
use top_cart::a5200::Scheme;
use top_state::{StateError, StateHash};
use top_time::Time;

use super::state::SlotPhase;
use super::*;
use crate::{
    CycleKind, Flow, Inspect, Observer, Play, ProbeEvent, Rewind, RuleMatch, RunOutcome, System,
    TableKind,
};

mod controllers;
mod ownership;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const RAM_CODE: u16 = 0x0600;
const BIOS_GATE: &str = "TOPEMU_A5200_BIOS";

fn stock_bios() -> Option<Vec<u8>> {
    use std::io::{self, Write};

    let Some(path) = env::var_os(BIOS_GATE) else {
        // Write directly so a passing test still reports its skip in JUnit.
        writeln!(io::stderr(), "SKIP Atari 5200 stock boot: set {BIOS_GATE}").unwrap();
        return None;
    };
    let bios = fs::read(path).unwrap();
    assert_eq!(
        format!("{:x}", Sha1::digest(&bios)),
        "6ad7a1e8c9fad486fbec9498cb48bf5bc3adc530"
    );
    Some(bios)
}

// Machine-code form of firmware/a5200-testboot/reset.s. The vectors and
// fill follow monitor.cfg. This keeps synthetic CI independent of ca65.
fn testboot() -> [u8; 2048] {
    let mut bios = [0xff; 2048];
    let code = [
        0x78, 0xd8, 0xa2, 0xff, 0x9a, 0xa9, 0x00, 0x85, 0x80, 0x6c, 0xfe, 0xbf, 0x4c, 0x0c, 0xf8,
    ];
    bios[..code.len()].copy_from_slice(&code);
    bios[0x7fa..].copy_from_slice(&[0x0c, 0xf8, 0x00, 0xf8, 0x0c, 0xf8]);
    bios
}

// testroms/a5200/hello.s, including the stock BIOS logo trailer.
fn hello() -> [u8; 4096] {
    let mut cart = [0xff; 4096];
    cart[..7].copy_from_slice(&[0xa9, 0xa5, 0x85, 0x80, 0x4c, 0x04, 0xb0]);
    cart[0xfe7..].copy_from_slice(&[
        0, 0x34, 0x2f, 0x30, 0x25, 0x2d, 0x35, 0, 0x34, 0x25, 0x33, 0x34, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0x12, 0x16, 0x00, 0xb0,
    ]);
    cart
}

fn boot(config: Config) -> System<A5200> {
    System::a5200_power_on(
        config,
        Scheme::Linear4,
        &hello(),
        FirmwareRole::Testboot,
        Some(&testboot()),
        INSTANCE,
    )
    .unwrap()
}

/// Place the machine in an authored state at the current cut.
fn tamper<T>(system: &mut System<A5200>, op: impl FnOnce(&mut Machine) -> T) -> T {
    system.access(&owner::KEY).with_auxiliary(op)
}

fn run(system: &mut System<A5200>, edge: u64) {
    let mut recovery = system.slot();
    assert!(
        matches!(system.run_until(&mut Play, Time::md(edge), &mut recovery), RunOutcome::Reached(cut) if cut.edge == edge)
    );
}

fn hash(system: &mut System<A5200>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn g(line: u16, cycle: u8) -> u64 {
    u64::from(line) * LINE_TICKS + u64::from(cycle) * SLOT_TICKS
}
fn e(line: u16, cycle: u8) -> u64 {
    g(line, cycle) + COLOUR_TICKS
}

#[derive(Default)]
struct BusTrace {
    events: Vec<ProbeEvent>,
    stop: Option<(u32, CycleKind)>,
}

impl Rewind for BusTrace {
    type Mark = usize;
    fn mark(&mut self) -> usize {
        self.events.len()
    }
    fn rewind(&mut self, to: &usize) {
        self.events.truncate(*to);
    }
}

impl Observer for BusTrace {
    type Reason = Vec<RuleMatch<()>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &top_bus::Event) {}
    fn apply(&mut self, _: u16, _: &top_bus::Apply) {}

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        self.events.push(*event);
        if let ProbeEvent::Before { addr, kind, .. } = *event
            && !resumed
            && self.stop == Some((addr, kind))
        {
            return Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }]);
        }
        Flow::Continue
    }
}

#[test]
fn a5200_testboot_reset_and_pin_clocks() {
    let mut sys = boot(Config::default());
    let mut inspect = Inspect::trace(BusTrace::default(), TableKind::Exact);
    let mut slot = sys.slot();
    let end = Time::md(50 * SLOT_TICKS);
    assert!(matches!(
        sys.run_until(&mut inspect, end, &mut slot),
        RunOutcome::Reached(_)
    ));
    let vectors: Vec<_> = inspect
        .obs
        .events
        .iter()
        .filter_map(|ev| match *ev {
            ProbeEvent::After {
                addr: addr @ (0xfffc | 0xfffd),
                data,
                ..
            } => Some((addr, data)),
            _ => None,
        })
        .collect();
    assert_eq!(vectors, [(0xfffc, 0), (0xfffd, 0xf8)]);
    let mailbox: Vec<_> = inspect
        .obs
        .events
        .iter()
        .filter_map(|ev| match *ev {
            ProbeEvent::After {
                addr: 0x80,
                kind: CycleKind::Write,
                data,
                ..
            } => Some(data),
            _ => None,
        })
        .collect();
    assert_eq!(mailbox, [0, 0xa5]);
    assert_eq!(sys.a5200_registers().s, 0xff);
    assert_eq!(sys.a5200_registers().p & 0x0c, 4);
    assert_eq!(sys.machine().pokey.half_clock(), end.edge / COLOUR_TICKS);
    assert_eq!(sys.a5200_peek(0xf7fd), 0xf8);
    assert_eq!(sys.a5200_peek(0x4ffe), sys.a5200_peek(0xbffe));
    assert_eq!(sys.a5200_peek(0xcf94), 0x0f);
    assert_eq!(sys.a5200_peek(0xefce), sys.a5200_peek(0xe80e));
    assert_eq!(sys.a5200_peek(0xd4fb), sys.a5200_peek(0xd40b));
}

#[test]
fn a5200_cold_dram_is_striped_for_every_seed() {
    for seed in [1, 2] {
        let sys = boot(Config {
            power: top_state::file::PowerOn {
                seed,
                ..Default::default()
            },
            ..Config::default()
        });
        for address in 0..0x4000 {
            let expected = if address % 8 < 4 { 0xff } else { 0 };
            assert_eq!(sys.a5200_peek(address), expected, "${address:04X}");
        }
    }
}

#[test]
fn a5200_power_seed_and_warm_reset() {
    let mut warm = boot(Config::default());
    let mut same = boot(Config::default());
    let mut other = boot(Config {
        power: top_state::file::PowerOn {
            seed: 1,
            ..Default::default()
        },
        ..Config::default()
    });
    assert_eq!(hash(&mut warm), hash(&mut same));
    assert_ne!(hash(&mut warm), hash(&mut other));
    tamper(&mut warm, |m| m.bus_write(0x3000, 0x11));
    tamper(&mut warm, |m| m.bus_write(0xe80e, 0x80));
    tamper(&mut warm, |m| m.bus_write(0xc01f, 3));
    run(&mut warm, g(3, 5));
    let reset = g(3, 5) + 1;
    warm.a5200_input(Some(Time::md(reset)), Input::WarmReset)
        .unwrap();
    run(&mut warm, g(3, 6) + 1);
    assert!(warm.machine().cpu.proposal().is_none());
    assert_eq!(warm.machine().antic.beam(), Beam { line: 0, cycle: 0 });
    assert_eq!(warm.machine().board.consol, Some(3));
    assert_eq!(warm.a5200_peek(0x3000), 0x11);
    assert_eq!(
        warm.machine().pokey.half_clock(),
        (g(3, 6) + 1).div_ceil(COLOUR_TICKS)
    );
    run(&mut warm, g(3, 60));
    assert_eq!(warm.a5200_peek(0x0080), 0xa5);
}

// Put a real SALLY store on the pins for a selected slot. The preceding
// operand fetches are isolated from the board to align with DMA slots
// that would otherwise obscure the target request. Only the normal board
// scheduler can strobe the store itself.
fn arm_store(sys: &mut System<A5200>, address: u16, value: u8) -> u64 {
    arm_absolute(sys, 0x8d, address, value)
}

fn arm_absolute(sys: &mut System<A5200>, opcode: u8, address: u16, value: u8) -> u64 {
    let mut cpu = Cpu::new(Registers {
        pc: RAM_CODE,
        a: value,
        ..Registers::ZERO
    });
    let [lo, hi] = address.to_le_bytes();
    for (cycle, byte) in [opcode, lo, hi].into_iter().enumerate() {
        let at = cycle as u64 * SLOT_TICKS;
        let request = cpu.proposal().unwrap();
        cpu.grant(
            request.id,
            at,
            Timing::timed(at + COLOUR_TICKS, at + COLOUR_TICKS, at + SLOT_TICKS),
        )
        .unwrap();
        cpu.effect(request.id, at + COLOUR_TICKS, |_| byte).unwrap();
        cpu.sample(request.id, at + COLOUR_TICKS, Lines::default())
            .unwrap();
        cpu.complete(request.id, at + SLOT_TICKS).unwrap();
    }
    let id = cpu.proposal().unwrap().id;
    tamper(sys, |m| m.cpu = cpu);
    id
}

fn program_at(sys: &mut System<A5200>, bytes: &[u8]) {
    tamper(sys, |m| {
        m.cpu = Cpu::new(Registers {
            pc: RAM_CODE,
            ..Registers::ZERO
        });
        assert!(m.dram.write(usize::from(RAM_CODE), bytes));
    });
}

fn wide_scroll(sys: &mut System<A5200>) {
    tamper(sys, |machine| {
        // ANTIC §7 mode E, wide, HSCROL=6. Constant page lets real
        // reads be distinguished from the CPU's byte at virtual c107.
        assert!(machine.dram.fill(0x2000, 256, 0x1e));
        assert!(
            machine
                .dram
                .write(0x0200, &[0x5e, 0x00, 0x20, 0x41, 0x00, 0x02])
        );
        machine.bus_write(0xd402, 0);
        machine.bus_write(0xd403, 2);
        machine.bus_write(0xd404, 6);
        machine.bus_write(0xd400, 0x23);
    });
}

#[test]
fn a5200_dma_cpu_write_ties_and_open_bus() {
    for (line, occupied) in [(0, 25), (8, 105)] {
        for (requested, granted) in [
            (occupied - 1, occupied - 1),
            (occupied, occupied + 1),
            (occupied + 1, occupied + 1),
        ] {
            let mut sys = boot(Config::default());
            if line == 8 {
                wide_scroll(&mut sys);
            }
            tamper(&mut sys, |m| m.bus_write(0x0310, 0x44));
            run(&mut sys, g(line, requested));
            let id = arm_store(&mut sys, 0x0310, 0xb6);
            if requested == occupied {
                let cpu_bus = sys.machine().board.cpu_bus;
                run(&mut sys, e(line, occupied) + 1);
                assert_eq!(sys.a5200_peek(0x0310), 0x44);
                assert_eq!(sys.a5200_peek(0xd500), cpu_bus);
                assert_eq!(sys.machine().cpu.proposal().unwrap().id, id);
                if line == 8 {
                    assert_eq!(sys.machine().board.shared_bus, 0x1e);
                }
                assert!(sys.machine().cpu.was_held());
            }
            run(&mut sys, e(line, granted) - 1);
            assert_eq!(sys.a5200_peek(0x0310), 0x44);
            run(&mut sys, e(line, granted));
            assert_eq!(sys.a5200_peek(0x0310), 0x44);
            run(&mut sys, e(line, granted) + 1);
            assert_eq!(sys.a5200_peek(0x0310), 0xb6);
            assert_eq!(sys.a5200_peek(0xd500), 0xb6);
            run(&mut sys, g(line, granted + 1) + 1);
            let core = &sys.machine().cpu;
            let next = core
                .proposal()
                .or_else(|| core.in_flight().map(|(request, _, _)| request));
            assert_ne!(next.unwrap().id, id);
        }
    }
    for requested in [106, 107, 108] {
        let mut sys = boot(Config::default());
        wide_scroll(&mut sys);
        assert!(tamper(&mut sys, |m| m
            .dram
            .set(usize::from(RAM_CODE + 3), 0xea)));
        if requested == 108 {
            run(&mut sys, g(8, 107));
            program_at(&mut sys, &[0xea]);
        }
        run(&mut sys, g(8, requested));
        arm_store(&mut sys, 0xd401, 0xbd);
        run(&mut sys, e(8, requested));
        assert_eq!(sys.machine().board.phase, SlotPhase::Granted);
        run(&mut sys, e(8, requested) + 1);
        assert_eq!(sys.machine().board.shared_bus, 0xbd);
        run(&mut sys, g(8, 109));
        let buffer = sys.machine().antic.line_buffer();
        assert_eq!(buffer[45], 0x1e); // real c105
        assert_eq!(buffer[46], if requested == 107 { 0xbd } else { 0xea });
    }
}

#[test]
fn a5200_wsync_strobe_and_release_ties() {
    for strobe in [103, 104, 105] {
        let mut sys = boot(Config::default());
        run(&mut sys, g(8, strobe));
        arm_store(&mut sys, 0xd40a, 0);
        run(&mut sys, e(8, strobe) - 1);
        run(&mut sys, e(8, strobe));
        run(&mut sys, e(8, strobe) + 1);
        run(&mut sys, g(8, strobe + 1) + 1);
        assert_eq!(sys.machine().board.phase, SlotPhase::Granted); // grace
        run(&mut sys, g(8, 107) + 1);
        assert_eq!(
            sys.machine().board.phase,
            if strobe == 103 {
                SlotPhase::Granted
            } else {
                SlotPhase::Rdy
            }
        );
    }
    let mut sys = boot(Config::default());
    wide_scroll(&mut sys);
    run(&mut sys, g(8, 100));
    // c100 is free in wide HSCROL=6. The c105 transfer is real DMA.
    arm_store(&mut sys, 0xd40a, 0);
    run(&mut sys, e(8, 104) + 1);
    let held = sys.machine().board.held_read;
    let id = sys.machine().cpu.proposal().unwrap().id;
    assert!(held.is_some());
    run(&mut sys, g(8, 105) - 1);
    run(&mut sys, g(8, 105));
    assert_eq!(sys.machine().cpu.proposal().unwrap().id, id);
    run(&mut sys, g(8, 105) + 1);
    assert_eq!(sys.machine().board.phase, SlotPhase::Dma);
    assert_eq!(sys.machine().board.held_read, held);
    run(&mut sys, g(8, 106) + 1);
    assert_eq!(sys.machine().board.phase, SlotPhase::Granted);
    assert_eq!(sys.machine().cpu.in_flight().unwrap().0.id, id);
}

#[test]
fn a5200_nmien_nmires_and_sally_entry_ties() {
    for (line, source) in [(8, 0x80), (248, 0x40)] {
        let setup = || {
            let mut sys = boot(Config::default());
            if line == 8 {
                tamper(&mut sys, |m| {
                    m.bus_write(0x0200, 0x80); // one-line blank with DLI
                    m.bus_write(0xd402, 0x00);
                    m.bus_write(0xd403, 0x02);
                    m.bus_write(0xd400, 0x20);
                });
            }
            sys
        };
        for (initial, write, expected) in [
            (0, source, [Some(8), Some(9), None]),
            (source, 0, [None, Some(8), Some(8)]),
        ] {
            for (strobe, pulse) in (6..=8).zip(expected) {
                let mut sys = setup();
                tamper(&mut sys, |m| m.bus_write(0xd40e, initial));
                run(&mut sys, g(line, strobe));
                arm_store(&mut sys, 0xd40e, write);
                for cycle in strobe..=9 {
                    run(&mut sys, e(line, cycle) - 1);
                    assert_eq!(sys.machine().antic.nmi(), pulse == Some(cycle));
                    run(&mut sys, e(line, cycle));
                    assert_eq!(sys.machine().antic.nmi(), pulse == Some(cycle));
                    run(&mut sys, e(line, cycle) + 1);
                }
            }
        }
        for strobe in [6, 7, 8] {
            let mut sys = setup();
            run(&mut sys, g(line, strobe));
            arm_store(&mut sys, 0xd40f, 0);
            run(&mut sys, e(line, strobe) - 1);
            run(&mut sys, e(line, strobe));
            run(&mut sys, e(line, strobe) + 1);
            run(&mut sys, e(line, 8) + 1);
            assert_eq!(sys.a5200_peek(0xd40f) & source != 0, strobe != 8);
        }
    }
    for (first, vector) in [(3, 0xfffe), (4, 0xfffe), (5, 0xfffa)] {
        let mut sys = boot(Config::default());
        tamper(&mut sys, |m| m.bus_write(0xd40e, 0x40));
        run(&mut sys, g(248, first));
        program_at(&mut sys, &[0x00, 0xea]); // BRK executes the IRQ bus sequence.
        let mut inspect = Inspect::trace(BusTrace::default(), TableKind::Exact);
        let mut slot = sys.slot();
        assert!(matches!(
            sys.run_until(&mut inspect, Time::md(g(248, 23)), &mut slot),
            RunOutcome::Reached(_)
        ));
        let vectors: Vec<_> = inspect
            .obs
            .events
            .iter()
            .filter_map(|event| match event {
                ProbeEvent::After {
                    addr: addr @ (0xfffa | 0xfffe),
                    ..
                } => Some(*addr),
                _ => None,
            })
            .collect();
        assert_eq!(vectors.first(), Some(&vector));
        assert_eq!(vectors.contains(&0xfffa), first != 4);
    }
}

#[test]
fn a5200_dli_survives_a_real_dma_hold() {
    let mut sys = boot(Config::default());
    tamper(&mut sys, |machine| {
        assert!(machine.dram.write(0x0200, &[0x1e, 0x9e]));
        machine.bus_write(0xd402, 0x00);
        machine.bus_write(0xd403, 0x02);
        machine.bus_write(0xd400, 0x21);
        machine.bus_write(0xd40e, 0x80);
    });
    // Move the stop comparator off the live even phase on line 8. c52
    // is occupied by ANTIC, so inject this one comparator write.
    run(&mut sys, e(8, 52));
    tamper(&mut sys, |m| m.antic.write(4, 2));
    run(&mut sys, g(9, 8));
    program_at(&mut sys, &[0xea; 32]);
    let request = sys.machine().cpu.proposal().unwrap();
    run(&mut sys, e(9, 8));
    assert!(sys.machine().antic.nmi());
    assert_eq!(sys.machine().board.phase, SlotPhase::Dma);
    run(&mut sys, g(9, 9));
    assert_eq!(sys.machine().cpu.proposal(), Some(request));
    let mut inspect = Inspect::trace(BusTrace::default(), TableKind::Exact);
    let mut slot = sys.slot();
    // SALLY gets every other slot until c19. Then the abnormal and the normal
    // playfield clocks take one phase each, mid-entry, until past c100.
    // Stop before line 10 can raise an NMI of its own.
    assert!(matches!(
        sys.run_until(&mut inspect, Time::md(g(10, 8)), &mut slot),
        RunOutcome::Reached(_)
    ));
    assert!(
        inspect
            .obs
            .events
            .iter()
            .any(|e| matches!(e, ProbeEvent::After { addr: 0xfffa, .. }))
    );
}

#[test]
fn a5200_lms_and_playfield_wrap_through_board_dram() {
    let mut sys = boot(Config::default());
    tamper(&mut sys, |machine| {
        machine.bus_write(0xd402, 0xff);
        machine.bus_write(0xd403, 0x07);
        machine.bus_write(0xd400, 0x22);
        machine.bus_write(0x07ff, 0x4e);
        machine.bus_write(0x0400, 0xff);
        machine.bus_write(0x0401, 0x2f);
        machine.bus_write(0x2fff, 0x5a);
        machine.bus_write(0x2000, 0xa5);
    });
    run(&mut sys, e(8, 22) + 1);
    assert_eq!(sys.machine().antic.line_buffer()[..2], [0x5a, 0xa5]);
    assert_eq!(sys.machine().board.shared_bus, 0xa5);
}

#[test]
fn a5200_antic_worked_line_dma_trace() {
    let mut sys = boot(Config::default());
    tamper(&mut sys, |m| {
        // ANTIC §7's normal mode 2 line 20 and first continuation. Two
        // blank instructions lead into its LMS at the $07ff boundary.
        assert!(m.dram.write(0x07fd, &[0x70, 0x30, 0x42]));
        assert!(m.dram.write(0x0400, &[0xff, 0x2f]));
        m.bus_write(0xd402, 0xfd);
        m.bus_write(0xd403, 0x07);
        m.bus_write(0xd407, 0x34);
        m.bus_write(0xd400, 0x3a);
    });
    for (line, occupied) in [(20, 89), (21, 54)] {
        let mut claimed = 0;
        let mut refresh = Vec::new();
        let mut names = Vec::new();
        let mut glyphs = Vec::new();
        let mut special = Vec::new();
        for c in 0..114 {
            run(&mut sys, g(line, c) + 1);
            let m = sys.machine();
            let slot = m.probe.slot.unwrap();
            claimed += u8::from(slot.halt);
            if slot.refresh {
                refresh.push(c);
            }
            if let Some(address) = slot.special_address {
                special.push((c, address));
            }
            if let Some(address) = m.antic.playfield_address() {
                if line == 20 && c % 2 == 0 {
                    names.push((c, address));
                } else {
                    glyphs.push(c);
                }
            }
        }
        assert_eq!(claimed, occupied);
        assert_eq!(glyphs, (21..=99).step_by(2).collect::<Vec<_>>());
        if line == 20 {
            assert_eq!(
                special,
                [
                    (0, 0x3314),
                    (1, 0x07ff),
                    (2, 0x3414),
                    (3, 0x3514),
                    (4, 0x3614),
                    (5, 0x3714),
                    (6, 0x0400),
                    (7, 0x0401)
                ]
            );
            assert_eq!(names.first(), Some(&(18, 0x2fff)));
            assert_eq!(names.get(1), Some(&(20, 0x2000)));
            assert_eq!(names.last(), Some(&(96, 0x2026)));
            assert_eq!(refresh, [98]);
        } else {
            assert_eq!(
                special,
                [
                    (0, 0x3315),
                    (2, 0x3415),
                    (3, 0x3515),
                    (4, 0x3615),
                    (5, 0x3715)
                ]
            );
            assert!(names.is_empty());
            assert_eq!(refresh, [26, 30, 34, 38, 42, 46, 50, 54, 58]);
        }
    }
}

fn mode_e(sys: &mut System<A5200>, control: u8) {
    tamper(sys, |m| {
        assert!(m.dram.write(0x1100, &[0x4e, 0x00, 0x10, 0x41, 0x00, 0x11]));
        assert!(m.dram.fill(0x1000, 40, 0x55));
        m.bus_write(0xd402, 0x00);
        m.bus_write(0xd403, 0x11);
        m.bus_write(0xd400, control);
    });
}

#[test]
fn a5200_antic_an_and_phantom_board_samples() {
    let mut sys = boot(Config::default());
    // The ORACLE0 probe's mode E data and display list after its eight
    // blank lines. ANTIC §4 specifies the expected pre-GTIA AN symbols.
    mode_e(&mut sys, 0x22);
    for x in 0..228_u8 {
        if x == 6 {
            run(&mut sys, g(8, 3));
            arm_store(&mut sys, 0x0300, 0x80);
        }
        run(&mut sys, g(8, 0) + u64::from(x) * COLOUR_TICKS + 1);
        let probe = &sys.machine().probe;
        let expected = match x {
            34..=47 | 208..=221 => 0,
            48..=207 => 4,
            _ => 2,
        };
        assert_eq!(probe.an, expected, "AN clock {x}");
        if x == 2 {
            assert_eq!(
                probe.pm,
                Some(PmDelivery {
                    target: PmTarget::Missiles,
                    byte: 0x4e,
                    odd_line: false
                })
            );
        }
        if x == 8 {
            assert_eq!(
                probe.pm,
                Some(PmDelivery {
                    target: PmTarget::Player(0),
                    byte: 0x80,
                    odd_line: false
                })
            );
            assert!(!probe.slot.unwrap().halt);
        }
    }
}

#[test]
fn a5200_gtia_odd_clock_collision_read_sees_real_player_dma() {
    let mut sys = boot(Config::default());
    mode_e(&mut sys, 0x3a);
    tamper(&mut sys, |m| {
        m.bus_write(0xd407, 0x34);
        m.bus_write(0x3408, 0x80);
        m.bus_write(0xc000, 55);
        m.bus_write(0xc01d, 2);
    });
    let sample = e(8, 27);
    run(&mut sys, g(8, 27));
    arm_absolute(&mut sys, 0xad, 0xc024, 0); // mirrored P0PF read
    run(&mut sys, sample);
    assert_eq!(sys.a5200_peek(0xc004), 0);
    run(&mut sys, sample + 1);
    assert_eq!(sys.a5200_peek(0xc004), 1);
    assert_eq!(sys.a5200_peek(0xd500), 1);
    run(&mut sys, g(8, 28) + 1);
    assert_eq!(sys.a5200_registers().a, 1);
}

#[test]
fn a5200_gtia_held_colour_survives_positional_restore() {
    let mut sys = boot(Config::default());
    mode_e(&mut sys, 0x22);
    tamper(&mut sys, |m| m.bus_write(0xc01b, 0x40)); // GTIA mode 9
    let edge = g(8, 24);
    run(&mut sys, edge + 1);
    assert_eq!(sys.machine().gtia.held_clock(), Some(48));
    let mut encoded = vec![0; sys.a5200_positional_len()];
    let mut scratch = sys.state_scratch();
    sys.a5200_encode(&mut encoded, &mut scratch).unwrap();
    let end = g(8, 28);
    run(&mut sys, end);
    let mut restored = boot(Config::default());
    restored.a5200_decode(&encoded, &mut scratch).unwrap();
    assert_eq!(restored.machine().gtia.held_clock(), Some(48));
    run(&mut restored, end);
    assert_eq!(hash(&mut restored), hash(&mut sys));
}

#[test]
fn a5200_split_and_restore_at_grant_effect_completion_and_held_read() {
    for (line, cycle, hold) in [(4, 7, false), (8, 104, true), (8, 105, true)] {
        let setup = || {
            let mut sys = boot(Config::default());
            if hold {
                wide_scroll(&mut sys);
                run(&mut sys, g(8, 100));
                arm_store(&mut sys, 0xd40a, 0);
            }
            sys.a5200_input(Some(Time::md(g(9, 15) + 7)), Input::WarmReset)
                .unwrap();
            sys
        };
        let end = g(12, 18) + 19;
        let mut continuous = setup();
        run(&mut continuous, end);
        let expected = hash(&mut continuous);
        for cut in [
            g(line, cycle),
            e(line, cycle) - 1,
            e(line, cycle),
            e(line, cycle) + 1,
            g(line, cycle + 1),
        ] {
            let mut split = setup();
            run(&mut split, cut);
            let mut saved = split.slot();
            split.save(&mut saved).unwrap();
            let mut scratch = split.state_scratch();
            let mut portable = vec![0; split.a5200_positional_len()];
            split.a5200_encode(&mut portable, &mut scratch).unwrap();
            let mut file_tools = split.a5200_file_tools().unwrap();
            let mut file = vec![0; file_tools.bound];
            let len = split.a5200_save_file(&mut file, &mut file_tools).unwrap();
            run(&mut split, end);
            assert_eq!(hash(&mut split), expected);
            split.load(&mut saved).unwrap();
            run(&mut split, end);
            assert_eq!(hash(&mut split), expected);
            let mut restored = boot(Config::default());
            restored.a5200_decode(&portable, &mut scratch).unwrap();
            run(&mut restored, end);
            assert_eq!(hash(&mut restored), expected);
            restored
                .a5200_load_file(&file[..len], &mut file_tools)
                .unwrap();
            run(&mut restored, end);
            assert_eq!(hash(&mut restored), expected);
            let mut wrong = boot(Config {
                model: Model::UniversalTwoPort,
                ..Config::default()
            });
            let before = hash(&mut wrong);
            assert_eq!(
                wrong.a5200_decode(&portable, &mut scratch),
                Err(StateError::Identity)
            );
            assert!(
                wrong
                    .a5200_load_file(&file[..len], &mut file_tools)
                    .is_err()
            );
            assert_eq!(hash(&mut wrong), before);
        }
    }
}

#[test]
fn a5200_exclusive_stop_and_nominal_field_prediction() {
    let mut sys = boot(Config::default());
    let field = sys.a5200_predict_field().unwrap();
    assert_eq!(field.target.edge, FIRST_FIELD_CUT);
    let mut inspect = Inspect::trace(
        BusTrace {
            stop: Some((0x80, CycleKind::Write)),
            ..Default::default()
        },
        TableKind::Exact,
    );
    inspect.stopping = true;
    let (mut recovery, mut endpoint) = (sys.slot(), sys.slot());
    let RunOutcome::Stopped { cut, stops } =
        sys.run_a5200_stoppable(&mut inspect, field.target, &mut recovery, &mut endpoint)
    else {
        panic!("expected a mailbox stop")
    };
    assert_eq!(stops[0].at, cut);
    assert!(!inspect.obs.events.iter().any(|e| matches!(
        e,
        ProbeEvent::After {
            addr: 0x80,
            kind: CycleKind::Write,
            ..
        }
    )));
    inspect.obs.stop = None;
    assert!(
        matches!(sys.run_a5200_stoppable(&mut inspect, field.target, &mut recovery, &mut endpoint), RunOutcome::Reached(cut) if cut == field.target)
    );
    assert_eq!(sys.a5200_peek(0x80), 0xa5);
    let mut straight = boot(Config::default());
    let mut straight_trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
    let mut slot = straight.slot();
    assert!(matches!(
        straight.run_until(&mut straight_trace, field.target, &mut slot),
        RunOutcome::Reached(_)
    ));
    assert_eq!(inspect.obs.events, straight_trace.obs.events);
    assert_eq!(hash(&mut sys), hash(&mut straight));
    assert!(!sys.a5200_field_info(field).unwrap().aligned);
    let second = sys.a5200_predict_field().unwrap();
    assert_eq!(second.target.edge - field.target.edge, FIELD_TICKS);
    run(&mut sys, second.target.edge);
    assert!(sys.a5200_field_info(second).unwrap().aligned);
}

/// The probe cartridge's two VCOUNT polls: wait for zero, then for nonzero.
const fn poll(pc: u16) -> Option<u8> {
    match pc {
        0x805f | 0x8062 => Some(0),
        0x8067 | 0x806a => Some(1),
        _ => None,
    }
}

/// Keeps one entry for each stay in a poll. MAME starts the beam at another
/// phase and steals fewer cycles on each line, so the turns cannot match.
fn without_polls(entries: impl Iterator<Item = (u16, u8)>) -> Vec<(u16, u8)> {
    let mut last = None;
    entries
        .filter(|&(pc, _)| {
            let previous = core::mem::replace(&mut last, poll(pc));
            last.is_none() || last != previous
        })
        .collect()
}

// Single-source (MAME). The ORACLE0 probe uses a prompt-entry trailer, so
// the comparison uses that probe and a separate run checks the hello logo path.
#[test]
fn a5200_stock_bios_pc_and_vcount_oracle() {
    let Some(bios) = stock_bios() else {
        return;
    };
    let oracle = PathBuf::from(
        env::var_os("TOPEMU_A5200_ORACLE_DIR")
            .expect("directory with verified ORACLE0 reset.csv and probe.a52"),
    );
    let cart = fs::read(oracle.join("probe.a52")).unwrap();
    let rows = fs::read(oracle.join("reset.csv")).unwrap();
    assert_eq!(
        format!("{:x}", Sha1::digest(&cart)),
        "fc1f729143c98c6236b2d87be9f4e6fceffe1bf5"
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(&rows)),
        "b64124620a3b762d31ce7f2422ea0e63fd732f163e18b40669117d0f7e4f3ffb"
    );
    let mut sys = System::a5200_power_on(
        Config::default(),
        Scheme::Linear16OneChip,
        &cart,
        FirmwareRole::Stock,
        Some(&bios),
        INSTANCE,
    )
    .unwrap();
    let mut rows = core::str::from_utf8(&rows).unwrap().lines();
    assert_eq!(rows.next(), Some("pc,vcount"));
    let expected = without_polls(rows.map(|row| {
        let (pc, vcount) = row.split_once(',').unwrap();
        (
            u16::from_str_radix(pc, 16).unwrap(),
            u8::from_str_radix(vcount, 16).unwrap(),
        )
    }));
    let mut inspect = Inspect::trace(BusTrace::default(), TableKind::Exact);
    let mut slot = sys.slot();
    let mut entries = Vec::new();
    for slot_index in 0..3 * FIELD_TICKS / SLOT_TICKS {
        let target = Time::md(slot_index * SLOT_TICKS + 1);
        assert!(matches!(
            sys.run_until(&mut inspect, target, &mut slot),
            RunOutcome::Reached(_)
        ));
        if let Some(ProbeEvent::Insn { pc, .. }) = inspect.obs.events.last() {
            entries.push((u16::try_from(*pc).unwrap(), sys.a5200_peek(0xd40b)));
        }
        inspect.obs.events.clear();
    }
    let mut actual = without_polls(entries.into_iter());
    actual.truncate(expected.len());
    let pcs = |flow: &[(u16, u8)]| flow.iter().map(|&(pc, _)| pc).collect::<Vec<_>>();
    assert_eq!(pcs(&actual), pcs(&expected));
    // The first poll aligns both machines to the start of a field.
    let synced = expected.iter().position(|&(pc, _)| pc == 0x8064).unwrap();
    for (ours, mame) in actual[synced..].iter().zip(&expected[synced..]) {
        if poll(ours.0).is_none() {
            assert_eq!(ours, mame);
        }
    }

    let mut logo = System::a5200_power_on(
        Config::default(),
        Scheme::Linear4,
        &hello(),
        FirmwareRole::Stock,
        Some(&bios),
        INSTANCE,
    )
    .unwrap();
    run(&mut logo, 600 * FIELD_TICKS);
    assert_eq!(logo.a5200_peek(0x80), 0xa5);
    assert!((0xb004..0xb007).contains(&logo.a5200_registers().pc));
}

#[test]
fn a5200_open_bios_hands_off_to_the_hello_cartridge() {
    assert_eq!(format!("{:x}", Sha1::digest(OPEN_BIOS)), OPEN_BIOS_SHA1);
    let pinned = include_str!("../../../../firmware/a5200-open/sha256");
    assert_eq!(
        format!("{:x}", Sha256::digest(OPEN_BIOS)),
        pinned.split_whitespace().next().unwrap()
    );
    let mut system = System::a5200_power_on(
        Config::default(),
        Scheme::Linear4,
        &hello(),
        FirmwareRole::Open,
        None,
        INSTANCE,
    )
    .unwrap();
    // The monitor hands off when its low frame counter reaches 255.
    run(&mut system, 270 * FIELD_TICKS);
    assert_eq!(system.a5200_peek(0x80), 0xa5);
    assert!((0xb004..0xb007).contains(&system.a5200_registers().pc));
}

mod av;
