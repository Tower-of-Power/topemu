// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel, running programs assembled here by hand and
//! placed in the firmware socket.

extern crate alloc;

use alloc::{vec, vec::Vec};
use core::{convert::Infallible, num::NonZeroU64};

use top_bus::{Apply, CycleKind, Event, Flow, Observer, ProbeEvent};
use top_coleco::{controller::SuperAction, memory::FIRMWARE_LEN, timing};
use top_core::{Inspect, Rewind, RunOutcome, System, TableKind};
use top_state::{Slot, StateHash, file::Directory};
use top_time::Time;

use super::*;

const CLOCK: u64 = timing::CPU_TICKS as u64;

/// Completed bus cycles in order.
#[derive(Default)]
struct Cycles(Vec<Seen>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Seen {
    kind: CycleKind,
    addr: u32,
    grant: u64,
    effect: u64,
    end: u64,
}

impl Observer for Cycles {
    type Reason = Infallible;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, event: &Event) {
        if let Event::Cycle {
            kind,
            addr,
            grant,
            effect,
            end,
            ..
        } = *event
        {
            self.0.push(Seen {
                kind,
                addr,
                grant,
                effect,
                end,
            });
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
        Flow::Continue
    }
}

impl Rewind for Cycles {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.0.len()
    }

    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

/// An 8 KiB image with code at the given addresses and `NOP` elsewhere.
fn image(parts: &[(usize, &[u8])]) -> Firmware {
    let mut rom = vec![0; FIRMWARE_LEN];
    for (at, code) in parts {
        rom[*at..*at + code.len()].copy_from_slice(code);
    }
    rom.into()
}

fn power_on(config: Config, firmware: &Firmware) -> System<Coleco> {
    Coleco::power_on(
        config,
        Some(firmware.clone()),
        Cartridge::Empty,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn run_to(system: &mut System<Coleco>, tick: u64) -> Vec<Seen> {
    let mut trace = Inspect::trace(Cycles::default(), TableKind::Exact);
    let at = Time::md(tick);
    let mut recovery = system.slot();
    assert_eq!(
        system.run_until(&mut trace, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    trace.obs.0
}

fn hash(system: &mut System<Coleco>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn ram(system: &System<Coleco>, offset: u16) -> u8 {
    system.machine().board().memory().read_ram(offset)
}

/// Clocks from the first fetch at one address to the first at another.
fn clocks(cycles: &[Seen], from: u32, to: u32) -> u64 {
    let fetch = |addr| {
        cycles
            .iter()
            .find(|cycle| cycle.kind == CycleKind::Fetch && cycle.addr == addr)
            .unwrap()
            .grant
    };
    (fetch(to) - fetch(from)) / CLOCK
}

#[test]
fn every_opcode_fetch_pays_one_clock() {
    let firmware = image(&[(
        0,
        &[
            0x00, // $00: NOP
            0xcb, 0x47, // $01: BIT 0,A
            0xdd, 0x21, 0x00, 0x70, // $03: LD IX,$7000
            0xdd, 0xcb, 0x00, 0x46, // $07: BIT 0,(IX+0)
            0x3a, 0x00, 0x70, // $0B: LD A,($7000)
            0x76, // $0E: HALT
        ],
    )]);
    let mut system = power_on(Config::default(), &firmware);
    let cycles = run_to(&mut system, 200 * CLOCK);
    assert_eq!(clocks(&cycles, 0x00, 0x01), 4 + 1);
    assert_eq!(clocks(&cycles, 0x01, 0x03), 8 + 2);
    assert_eq!(clocks(&cycles, 0x03, 0x07), 14 + 2);
    // The displacement and the last byte are reads, not opcode fetches.
    assert_eq!(clocks(&cycles, 0x07, 0x0b), 20 + 2);
    assert_eq!(clocks(&cycles, 0x0b, 0x0e), 13 + 1);
    // HALT repeats a dummy fetch of the next address.
    let halted: Vec<_> = cycles
        .iter()
        .filter(|cycle| cycle.addr == 0x0f)
        .map(|cycle| cycle.grant)
        .collect();
    assert!(halted.len() > 10);
    assert!(halted.windows(2).all(|pair| pair[1] - pair[0] == 5 * CLOCK));
}

#[test]
fn only_a_sound_write_holds_the_processor() {
    let firmware = image(&[(
        0,
        &[
            0x3e, 0x9f, // $00: LD A,$9F
            0xd3, 0xff, // $02: OUT ($FF),A
            0xd3, 0x80, // $04: OUT ($80),A
            0xdb, 0xff, // $06: IN A,($FF)
            0x76, // $08: HALT
        ],
    )]);
    let mut system = power_on(Config::default(), &firmware);
    let cycles = run_to(&mut system, 300 * CLOCK);
    assert_eq!(clocks(&cycles, 0x02, 0x04), 11 + 1 + 32);
    assert_eq!(clocks(&cycles, 0x04, 0x06), 11 + 1);
    assert_eq!(clocks(&cycles, 0x06, 0x08), 11 + 1);
    // The byte lands at the normal end of the write; the hold follows.
    let write = cycles
        .iter()
        .find(|cycle| cycle.kind == CycleKind::IoWrite)
        .unwrap();
    assert_eq!(write.effect - write.grant, 4 * CLOCK);
    assert_eq!(write.end - write.effect, 32 * CLOCK);
    let attenuation = system.machine().board().sound().tone_registers().1[0];
    assert_eq!(attenuation, 0x0f);
}

/// Enables both interrupts and counts them: NMI at `$7000`, INT at `$7001`.
fn counting_firmware() -> Firmware {
    image(&[
        (
            0,
            &[
                0x31, 0x00, 0x74, // LD SP,$7400
                0xaf, // XOR A
                0x32, 0x00, 0x70, // LD ($7000),A
                0x32, 0x01, 0x70, // LD ($7001),A
                0x3e, 0xe0, 0xd3, 0xbf, // register 1 = $E0
                0x3e, 0x81, 0xd3, 0xbf, //
                0xed, 0x56, // IM 1
                0xfb, // EI
                0x18, 0xfe, // JR $
            ],
        ),
        (
            0x38,
            &[
                0xf5, 0x3a, 0x01, 0x70, 0x3c, 0x32, 0x01, 0x70, // count
                // Wait for the pulse to end: DJNZ over at least 40 clocks.
                0x06, 0x08, 0x10, 0xfe, //
                0xf1, 0xfb, 0xc9, // POP AF; EI; RET
            ],
        ),
        (
            0x66,
            &[
                0xf5, 0x3a, 0x00, 0x70, 0x3c, 0x32, 0x00, 0x70, // count
                0xdb, 0xbf, // read the status: releases the line
                0xf1, 0xed, 0x45, // POP AF; RETN
            ],
        ),
    ])
}

#[test]
fn the_video_interrupt_arrives_once_per_field() {
    for video in [VideoStandard::Ntsc, VideoStandard::Pal] {
        let config = Config {
            profile: BoardProfile::new(Model::ColecoVision, video),
            ..Config::default()
        };
        let mut system = power_on(config, &counting_firmware());
        for field in 1..=4u8 {
            run_to(&mut system, u64::from(field) * video.field_ticks());
            assert_eq!(ram(&system, 0), field);
            assert!(!system.machine().board().nmi_asserted());
        }
        assert_eq!(ram(&system, 1), 0);
    }
}

#[test]
fn a_turning_roller_interrupts_the_processor() {
    let config = Config {
        controllers: ControllerBay::Separate([
            PortDevice::Empty,
            PortDevice::SuperAction(SuperAction::RELEASED),
        ]),
        ..Config::default()
    };
    let mut system = power_on(config, &counting_firmware());
    for step in 1..=16u64 {
        run_to(&mut system, step * 100_003);
        system.coleco_turn(ControllerPort::Two, true).unwrap();
    }
    run_to(&mut system, 17 * 100_003);
    // Four steps to a pulse.
    assert_eq!(ram(&system, 1), 4);
}

/// Reaches every kind of cycle in a loop, with the video interrupt on.
fn busy_firmware() -> Firmware {
    image(&[
        (
            0,
            &[
                0x31, 0x00, 0x74, // LD SP,$7400
                0x3e, 0xe0, 0xd3, 0xbf, // register 1 = $E0
                0x3e, 0x81, 0xd3, 0xbf, //
                0xdd, 0x21, 0x10, 0x70, // $0B: LD IX,$7010
                0x3e, 0x95, 0xd3, 0xff, // $0F: sound write
                0xdd, 0xcb, 0x00, 0xc6, // $13: SET 0,(IX+0)
                0xd3, 0x51, // $17: module sound data
                0xdb, 0xfc, // $19: controller one
                0xdd, 0x34, 0x01, // $1B: INC (IX+1)
                0x18, 0xeb, // $1E: JR $0B
            ],
        ),
        (0x66, &[0xf5, 0xdb, 0xbf, 0xf1, 0xed, 0x45]),
    ])
}

/// Save at a cut, by slot and by file, then compare both continuations with
/// the run that never stopped.
fn check_cut(config: Config, firmware: &Firmware, cut: u64, end: u64, expected: StateHash) {
    let mut system = power_on(config, firmware);
    run_to(&mut system, cut);
    let at_cut = hash(&mut system);
    let mut slot: Slot<Machine> = system.slot();
    system.save(&mut slot).unwrap();
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.coleco_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.coleco_save_file(&mut file, &mut scratch).unwrap();
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "stopped at {cut}");

    system.load(&mut slot).unwrap();
    assert_eq!(system.cut(), Time::md(cut));
    assert_eq!(hash(&mut system), at_cut);
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "slot at {cut}");

    let mut fresh = power_on(config, firmware);
    let mut directory = Directory::new(entries);
    fresh
        .coleco_load_file(&file[..length], &mut scratch, &mut directory)
        .unwrap();
    assert_eq!(fresh.cut(), Time::md(cut));
    run_to(&mut fresh, end);
    assert_eq!(hash(&mut fresh), expected, "file at {cut}");
}

#[test]
fn a_cut_anywhere_in_a_cycle_restores_identically() {
    let firmware = busy_firmware();
    let config = Config {
        expansion: Expansion::SuperGameModule,
        ..Config::default()
    };
    let end = 1_500 * CLOCK;
    let mut whole = power_on(config, &firmware);
    let cycles = run_to(&mut whole, end);
    let expected = hash(&mut whole);

    let first = |kind, addr| {
        *cycles
            .iter()
            .find(|cycle| cycle.kind == kind && cycle.addr & 0xff == addr)
            .unwrap()
    };
    let sound = first(CycleKind::IoWrite, 0xff);
    let prefix = first(CycleKind::Fetch, 0x13);
    let second = first(CycleKind::Fetch, 0x14);
    assert_eq!(second.grant, prefix.end);
    let mut cuts = vec![
        // Inside the hold of a sound write, and at both of its ends.
        sound.effect,
        sound.effect + 1,
        sound.effect + 16 * CLOCK + 7,
        sound.end - CLOCK,
        sound.end - 1,
        sound.end,
        // Between the two prefix fetches of `DD CB`.
        second.grant,
        second.grant + 1,
    ];
    // Every clock of an opcode fetch, on and off the clock edge.
    for clock in 0..=u64::from(FETCH_CLOCKS) {
        cuts.extend([
            prefix.grant + clock * CLOCK,
            prefix.grant + clock * CLOCK + 1,
        ]);
    }
    for cut in cuts {
        check_cut(config, &firmware, cut, end, expected);
    }
}

#[test]
fn cuts_around_both_interrupts_restore_identically() {
    let firmware = counting_firmware();
    let config = Config::default();
    let frame = u64::from(timing::ACTIVE_LINES) * u64::from(timing::LINE_TICKS);
    let end = frame + 400 * CLOCK;
    let mut whole = power_on(config, &firmware);
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    for offset in [0, 1, 29, 30, 31, 45, 100, 1_000] {
        check_cut(config, &firmware, frame + offset, end, expected);
    }
}

#[test]
fn an_interrupt_pulse_survives_a_restore() {
    let config = Config {
        controllers: ControllerBay::Separate([
            PortDevice::SuperAction(SuperAction::RELEASED),
            PortDevice::Empty,
        ]),
        ..Config::default()
    };
    let start = 200_000;
    let release = start + board::INT_PULSE_TICKS;
    let end = start + 100_000;
    let fire = |system: &mut System<Coleco>| {
        run_to(system, start);
        for _ in 0..4 {
            system.coleco_turn(ControllerPort::One, true).unwrap();
        }
    };
    let mut whole = power_on(config, &counting_firmware());
    fire(&mut whole);
    run_to(&mut whole, end);
    assert_eq!(ram(&whole, 1), 1);
    let expected = hash(&mut whole);
    for cut in [start, start + 1, release - 1, release, release + 1] {
        let mut system = power_on(config, &counting_firmware());
        fire(&mut system);
        run_to(&mut system, cut);
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected);
        system.load(&mut slot).unwrap();
        run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "restored at {cut}");
    }
}

#[test]
fn observation_does_not_change_the_machine() {
    let firmware = busy_firmware();
    let end = 50_000;
    let mut traced = power_on(Config::default(), &firmware);
    run_to(&mut traced, end);
    let mut played = power_on(Config::default(), &firmware);
    let mut recovery = played.slot();
    let at = Time::md(end);
    assert!(matches!(
        played.run_until(&mut top_core::Play, at, &mut recovery),
        RunOutcome::Reached(reached) if reached == at
    ));
    assert_eq!(hash(&mut played), hash(&mut traced));
}
